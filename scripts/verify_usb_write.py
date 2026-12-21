"""Exercise USB FAT32 write opt-in with private QEMU disks and check them offline."""
import argparse
import hashlib
from pathlib import Path
import re
import select
import socket
from struct import unpack
import subprocess
import tempfile
import time

from usb_bot import Storage
from verify_xhci import ROOT, guest


def fixture(folder, name, content, hidden=0, mib=64, spc=1):
    path = folder / f"{name}.raw"
    with path.open("xb") as disk:
        disk.truncate(mib * 1024 * 1024)
    subprocess.run(["mkfs.fat", "-F", "32", "-s", str(spc), "-h", str(hidden), "-n", name.upper(), str(path)], check=True)
    subprocess.run(["mcopy", "-i", str(path), "-", "::NOTE.TXT"], input=content, check=True)
    return path


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").digest()


def open_run(send, wait, start):
    send("sendkey meta_l-r 85", 1.2)
    run = wait("desktop PE role=1 ", start)
    window = wait(r"window geometry hwnd=(\d+) rect=[^ ]+ parent=0 ", run.end())
    wait(f"window show role=1 hwnd={window.group(1)} ", window.end())
    time.sleep(0.4)


def desktop(folder, iso, kvm, opt_in, devices, action, ehci=False):
    log = folder / "desktop.log"
    command = guest(iso, log, kvm, desktop=True) + [
        "-device", "usb-ehci,id=hc" if ehci else "qemu-xhci,id=hc",
        "-device", "usb-kbd,bus=hc.0,port=1",
        "-device", "usb-mouse,bus=hc.0,port=2",
    ] + devices
    with subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
        def send(key, pause=0.16):
            vm.stdin.write((key + "\n").encode())
            vm.stdin.flush()
            time.sleep(pause)

        def wait(pattern, start=0, timeout=15):
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                text = log.read_text(errors="replace") if log.exists() else ""
                if (vm.poll() is not None or "panic" in text or "USB hotplug stopped" in text
                        or "EHCI hotplug stopped" in text):
                    break
                match = re.compile(pattern).search(text, start)
                if match:
                    return match
                time.sleep(0.1)
            raise RuntimeError(f"Missing {pattern} in {log}\n{text[-1100:]}")

        def edit(name, text, command=r"notepad.exe d:\note.txt"):
            start = len(log.read_text(errors="replace"))
            open_run(send, wait, start)
            keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot", " ": "spc"}
            keys['"'] = "shift-apostrophe"
            for c in command:
                send(f"sendkey {keys.get(c, c)} 60")
            send("sendkey ret 80", 1.5)
            editor = wait(r"desktop PE role=4 pid=(\d+) ", start)
            pid = editor.group(1)
            window = wait(r"window geometry hwnd=(\d+) rect=[^ ]+ parent=0 ", editor.end())
            wait(f"window show role=4 hwnd={window.group(1)} ", window.end())
            send(f"screendump {name}-opened.ppm", 0.3)
            send("sendkey ctrl-a 80" if name == "first" else "sendkey ctrl-home 80")
            for c in text:
                send(f"sendkey {c} 60")
            send("sendkey ctrl-s 80", 1.1)
            send(f"screendump {name}-saved.ppm", 0.3)
            send("sendkey alt-f4 80", 0.6)
            wait(f"desktop process exited pid={pid} status=0 mappings_retired=true", start)

        try:
            if opt_in:
                # The standard ISO keeps writes off by default. Choose its
                # experimental entry during the five-second boot countdown.
                time.sleep(2.5)
                send("sendkey w 100")
            wait("compositor present pid=", timeout=120)
            time.sleep(0.8)
            action(send, wait, edit)
        finally:
            vm.terminate()
            try:
                vm.wait(5)
            except subprocess.TimeoutExpired:
                vm.kill()


def fill_root(folder, path, count, directory=""):
    # Batch ordinary short names so directory growth and long-name
    # collisions can be exercised separately from the volume quota.
    source = folder / f"fill-{path.stem}-{directory}"
    source.mkdir()
    files = []
    for i in range(count):
        file = source / f"F{i:03d}.TXT"
        file.write_bytes(f"entry {i}".encode())
        files.append(str(file))
    if directory:
        subprocess.run(["mmd", "-i", str(path), "::/" + directory], check=True)
    dest = f"::/{directory}/" if directory else "::/"
    subprocess.run(["mcopy", "-i", str(path), *files, dest], check=True)


def check_fill(folder, path, count, directory=""):
    dest = folder / f"check-{path.stem}-{directory}"
    dest.mkdir()
    pattern = f"::{directory}/F*.TXT"
    subprocess.run(["mcopy", "-i", str(path), pattern, str(dest)], check=True)
    for i in range(count):
        if (dest / f"F{i:03d}.TXT").read_bytes() != f"entry {i}".encode():
            raise RuntimeError(f"Unrelated file changed in {dest} at {i}")


def exercise(folder, iso, kvm, opt_in, ehci=False):
    folder.mkdir()
    log = folder / "desktop.log"
    command = []
    # With small clusters these images need a retained ownership map.
    # Check its lifetime across hot removal, mount refusal and shutdown.
    mib = 256 if opt_in else 64
    writable = fixture(folder, "first", b"before", mib=mib)
    protected = fixture(folder, "locked", b"protected")
    # Cross several USB transfers and a page boundary. Preserve every
    # untouched byte when Notepad inserts a prefix on the replacement.
    original_text = b"".join(f" line {n:03d} from the replacement disk\r\n".encode() for n in range(150))
    next_disk = fixture(folder, "second", original_text, mib=mib)
    if opt_in:
        # Force one catalog loan on each D: incarnation. The first is
        # unplugged while mounted, the second is present at shutdown.
        for path in (writable, next_disk):
            fill_root(folder, path, 256)
    large_root = fixture(folder, "fallback", b"test", mib=mib)
    # 2,049 entries including NOTE.TXT and one large directory.
    fill_root(folder, large_root, 2047, "SET")
    disks = {"first": writable, "locked": protected, "second": next_disk, "extra": large_root}
    originals = {name: digest(path) for name, path in disks.items()}
    for name, path in disks.items():
        ro = "on" if name == "locked" else "off"
        command += ["-drive", f"if=none,id={name},file={path},format=raw,readonly={ro}"]
    command += ["-device", "usb-storage,id=a,bus=hc.0,port=3,drive=first",
                "-device", "usb-storage,id=b,bus=hc.0,port=4,drive=locked"]

    def action(send, wait, edit):
        rw = str(opt_in).lower()
        wait(f"disk D: format=Fat32 sectors={mib * 2048} mounted=true writable={rw}", timeout=3)
        wait("disk E: format=Fat32 sectors=131072 mounted=true writable=false", timeout=3)
        if opt_in:
            edit("first", "saved")
            start = len(log.read_text(errors="replace"))
            send("device_del a", 0.5)
            wait("USB storage removed", start)
            send("device_add usb-storage,id=c,bus=hc.0,port=3,drive=second")
            wait("FAT map D released pages=", start)
            wait("FAT catalog D released blocks=1", start)
            wait(f"disk D: format=Fat32 sectors={mib * 2048} mounted=true writable=true", start)
            edit("second", "again")
            start = len(log.read_text(errors="replace"))
            send("device_del b", 0.5)
            wait("USB storage removed", start)
            send("device_add usb-storage,id=d,bus=hc.0,port=4,drive=extra")
            wait("FAT map E released pages=", start)
            wait("FAT catalog E released blocks=7", start)
            wait(f"disk E: format=Fat32 sectors={mib * 2048} mounted=true writable=false", start)
            # With a writable drive still mounted, use Start > Shut Down.
            for _ in range(4):
                send("mouse_move -60 46")
            send("mouse_move -6 2")
            for i in range(2):
                send("mouse_button 1", 0.1)
                send("mouse_button 0", 0.7)
                if i == 0:
                    send("mouse_move 59 -16", 0.3)
            send("screendump power.ppm", 0.4)
            send("sendkey ret 80", 1)
            for _ in range(50):
                if "shutdown processes retired" in log.read_text(errors="replace"):
                    break
                time.sleep(0.2)
            text = log.read_text(errors="replace")[start:]
            if ("shutdown processes retired" not in text or "optional disk stop failed" in text
                    or "FAT map D released pages=" not in text
                    or "FAT catalog D released blocks=1" not in text
                    or "USB flush failed" in text or "panic" in text
                    or len(re.findall(r"device stopped instance=USBSTOR.*state=Stopped", text)) < 2):
                raise RuntimeError(f"USB shutdown failed in {log}")

    desktop(folder, iso, kvm, opt_in, command, action, ehci)
    # No image is inspected or opened by host tools while QEMU owns it.
    for name, path in disks.items():
        subprocess.run(["fsck.fat", "-n", str(path)], check=True)
        if not opt_in or name in ("locked", "extra"):
            if originals[name] != digest(path):
                raise RuntimeError(f"Unexpected disk modification: {path}")
        else:
            data = subprocess.check_output(["mtype", "-i", str(path), "::NOTE.TXT"])
            check_fill(folder, path, 256)
            expected = b"saved" if name == "first" else b"again" + original_text
            if data != expected:
                raise RuntimeError(f"Unexpected saved data {data[:80]!r}")
    print(f"USB FAT32 opt_in={opt_in}: contents, protection and filesystem checks passed", flush=True)


def exercise_tree(folder, iso, kvm, growth=False):
    folder.mkdir()
    path = fixture(folder, "tree", b"root")
    # Start at 256 to force catalog growth, or 2,046 to reach the
    # volume ceiling on the second boot. In the larger fixture both
    # directories exceed 32 KiB. After the dot records and 1,021 files,
    # the first long-name record of the edited file occupies slot 1,023.
    if growth:
        subprocess.run(["mmd", "-i", str(path), "::Project Notes"], check=True)
    groups = [("", 253)] if growth else [("", 1022), ("Project Notes", 1021)]
    for directory, count in groups:
        fill_root(folder, path, count, directory)
    leaf = "Project Notes/long document name.txt"
    subprocess.run(["mcopy", "-i", str(path), "-", "::" + leaf], input=b"before", check=True)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        wait("disk D: format=Fat32 sectors=131072 mounted=true writable=true", timeout=3)
        # The larger D: uses 2,038 or 2,039 of the 2,048 shared records.
        # E: needs 8 extra on the first boot and 10 on the second.
        rw = str(growth or not remount).lower()
        wait(f"disk E: format=Fat32 sectors=131072 mounted=true writable={rw}", timeout=3)
        edit("second" if remount else "first", "again" if remount else "saved", r'notepad.exe "d:\project notes\long document name.txt"')
        send("sendkey meta_l-r 85", 1.2)
        keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot",
                " ": "spc", "/": "slash", '"': "shift-apostrophe"}
        parent = r"d:\project notes\new folder"
        target = parent + r"\after reboot" if remount else parent
        for c in f'cmd.exe /c md "{target}"':
            send(f"sendkey {keys.get(c, c)} 60")
        send("sendkey ret 80", 2)
        select_drive(send)
        click(send)
        send("screendump tree-safe.ppm", 0.4)
        wait("USB eject letter=68 status=0", timeout=4)
        wait(f"FAT catalog D released blocks={1 if growth else 7}", timeout=3)

    for remount in (False, True):
        # Wait for the first QEMU process to exit before inspecting or
        # reusing this disk. A second boot must rediscover the new folder.
        run = folder.with_name(folder.name + "-remount") if remount else folder
        if remount:
            run.mkdir()
        sibling = run / "sibling"
        sibling.mkdir()
        other = fixture(sibling, "sibling", b"unchanged")
        fill_root(sibling, other, 17 if remount else 15)
        before = digest(other)
        extra = ["-drive", f"if=none,id=other,file={other},format=raw",
                 "-device", "usb-storage,id=b,bus=hc.0,port=4,drive=other"]
        desktop(run, iso, kvm, True, devices + extra, action)
        if digest(other) != before:
            raise RuntimeError("The sibling disk changed")
        subprocess.run(["fsck.fat", "-n", str(path)], check=True)
        for name, expected in [(leaf, b"againsaved" if remount else b"saved"), ("NOTE.TXT", b"root")]:
            if subprocess.check_output(["mtype", "-i", str(path), "::" + name]) != expected:
                raise RuntimeError(f"Unexpected data in {name}")
        for directory, count in groups:
            check_fill(run, path, count, directory)
        created = "::Project Notes/new folder/" + ("after reboot/" if remount else "")
        subprocess.run(["mdir", "-i", str(path), created], check=True)
    print("USB FAT32 nested save, long folder creation and safe eject passed", flush=True)


def exercise_capacity(folder, iso, kvm, gib):
    # Sparse disks exercise full FAT geometry without materializing unused data.
    folder.mkdir()
    path = fixture(folder, "capacity", b"before", mib=gib * 1024, spc=64)
    # mkfs.fat can round the usable sector count down for alignment.
    with path.open("rb") as disk:
        sectors, = unpack("<I", disk.read(512)[32:36])
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        wait(f"USB storage slot=1 LUN=0 sectors={gib * 2097152} initially read-only", timeout=3)
        wait(f"disk D: format=Fat32 sectors={sectors} mounted=true writable=true", timeout=3)
        edit("first", "saved")
        select_drive(send)
        click(send)
        wait("USB eject letter=68 status=0")
        pages = wait(r"FAT map D bytes=\d+ pages=(\d+)").group(1)
        wait(f"FAT map D released pages={pages}")
        send("screendump capacity-safe.ppm", 0.3)

    desktop(folder, iso, kvm, True, devices, action)
    subprocess.run(["fsck.fat", "-n", str(path)], check=True)
    if subprocess.check_output(["mtype", "-i", str(path), "::NOTE.TXT"]) != b"saved":
        raise RuntimeError("Large volume edit was not preserved")
    print(f"USB FAT32 {gib} GiB save and eject passed", flush=True)


def run_probe(run, send, wait):
    start = len((run / "desktop.log").read_text(errors="replace"))
    send("sendkey meta_l-r 85", 1.2)
    keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot"}
    for c in r"d:\big.exe":
        send(f"sendkey {keys.get(c, c)} 60")
    send("sendkey ret 80", 1)
    pid = wait(r"desktop PE role=4 pid=(\d+) ", start).group(1)
    result = wait(rf"desktop process exited pid={pid} status=(\S+) mappings_retired=true", start, 180)
    if result.group(1) != "0":
        raise RuntimeError(f"USB probe failed at check {result.group(1)}")
    select_drive(send)
    click(send)
    wait("USB eject letter=68 status=0", start)


def exercise_explorer_progress(folder, iso, kvm, mode):
    folder.mkdir()
    path = fixture(folder, "transfer", b"first")
    payload = bytes(range(256)) * (16384 if mode == "finish" else 32768)
    subprocess.run(["mmd", "-i", str(path), "::Output"], check=True)
    for name, data in (("TEST.BIN", payload), ("ZETA.TXT", b"last")):
        subprocess.run(["mcopy", "-i", str(path), "-", "::" + name], input=data, check=True)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        def keys(*seq):
            for key in seq:
                send(f"sendkey {key} 80", 0.32)

        wait("disk D: format=Fat32 sectors=131072 mounted=true writable=true", timeout=3)
        open_computer(send)
        keys("home", "right", "ret", "home", "right", "shift-end", "ctrl-c", "home", "ret")
        send("sendkey ctrl-v 80", 0.1)
        send("screendump starting.ppm", 0.12)
        wait("size=1048576 patch=65536", timeout=12)
        send("screendump progress.ppm", 0.16)
        if mode == "finish":
            wait("size=3145728 patch=65536", timeout=60)
            send("screendump later.ppm", 0.3)
            wait(f"size={len(payload)} patch=0", timeout=90)
            time.sleep(1)
        elif mode == "button":
            for _ in range(4):
                send("mouse_move 77 55", 0.1)
            click(send)
        else:
            send("sendkey alt-f4 80" if mode == "close" else "sendkey esc 80", 1)
        point_at_eject(send)
        send(f"screendump {mode}.ppm")
        click(send)
        send("screendump eject.ppm")
        wait("USB eject letter=68 status=0", timeout=5)

    desktop(folder, iso, kvm, True, devices, action)
    subprocess.run(["fsck.fat", "-n", str(path)], check=True)
    for name, data in (("NOTE.TXT", b"first"), ("TEST.BIN", payload), ("ZETA.TXT", b"last"),
                       ("Output/NOTE.TXT", b"first")):
        if subprocess.check_output(["mtype", "-i", str(path), "::" + name]) != data:
            raise RuntimeError(f"Transfer changed {name}")
    for name in ("TEST.BIN", "ZETA.TXT"):
        if mode == "finish":
            copied = subprocess.check_output(["mtype", "-i", str(path), "::Output/" + name])
            if copied != (payload if name == "TEST.BIN" else b"last"):
                raise RuntimeError(f"Bad transfer of {name}")
        elif not subprocess.run(["mdir", "-i", str(path), "::Output/" + name], capture_output=True).returncode:
            raise RuntimeError(f"Unexpected destination {name} after cancellation")
    print(f"Explorer progress, {mode}, payload and cleanup checks passed", flush=True)


def exercise_copy_progress(folder, iso, kvm, probe):
    folder.mkdir()
    path = fixture(folder, "progress", b"first")
    payload = bytes(range(256)) * 8192
    subprocess.run(["mcopy", "-i", str(path), str(probe), "::BIG.EXE"], check=True)
    subprocess.run(["mcopy", "-i", str(path), "-", "::SOURCE.BIN"], input=payload, check=True)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        wait("disk D: format=Fat32 sectors=131072 mounted=true writable=true", timeout=3)
        run_probe(folder, send, wait)

    desktop(folder, iso, kvm, True, devices, action)
    subprocess.run(["fsck.fat", "-n", str(path)], check=True)
    for name in ("SOURCE", "DONE", "QUIET", "STOP"):
        actual = subprocess.check_output(["mtype", "-i", str(path), f"::{name}.BIN"])
        expected = payload[:65536] if name == "STOP" else payload
        if actual != expected:
            raise RuntimeError(f"Bad {name} progress result, {len(actual)} bytes")
    for name in ("CANCEL", "FLAG"):
        if not subprocess.run(["mdir", "-i", str(path), f"::{name}.BIN"], capture_output=True).returncode:
            raise RuntimeError(f"Retained {name} partial file")
    print("CopyFileExW stream, chunks, cancel, stop, quiet and flag passed", flush=True)


def exercise_list_selection(folder, iso, kvm, probe):
    folder.mkdir()
    path = fixture(folder, "list", b"first")
    subprocess.run(["mcopy", "-i", str(path), str(probe), "::BIG.EXE"], check=True)
    original = digest(path)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        wait("disk D: format=Fat32 sectors=131072 mounted=true writable=false", timeout=3)
        run_probe(folder, send, wait)

    desktop(folder, iso, kvm, False, devices, action)
    if digest(path) != original:
        raise RuntimeError("Report control probe changed the fixture")
    print("Single- and multi-select report controls passed", flush=True)


def exercise_explorer_full(folder, iso, kvm):
    folder.mkdir()
    path = fixture(folder, "full", b"first")
    # Two directories with 1,021 entries each, Output and two source
    # files leave room for only the first copy in the 2,048-entry catalog.
    for directory in ("Samples", "Spare"):
        fill_root(folder, path, 1021, directory)
    subprocess.run(["mmd", "-i", str(path), "::Output"], check=True)
    subprocess.run(["mcopy", "-i", str(path), "-", "::ZETA.TXT"], input=b"last", check=True)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        wait("disk D: format=Fat32 sectors=131072 mounted=true writable=true", timeout=3)
        open_computer(send)
        for key in ("home", "right", "ret", "end", "shift-left", "ctrl-c", "home", "ret", "ctrl-v"):
            send(f"sendkey {key} 80", 0.4)
        send("screendump partial.ppm")
        send("sendkey ret 80", 0.5)
        point_at_eject(send)
        click(send)
        wait("USB eject letter=68 status=0", timeout=3)

    desktop(folder, iso, kvm, True, devices, action)
    subprocess.run(["fsck.fat", "-n", str(path)], check=True)
    for name, value in (("NOTE.TXT", b"first"), ("ZETA.TXT", b"last"), ("Output/NOTE.TXT", b"first")):
        if subprocess.check_output(["mtype", "-i", str(path), "::" + name]) != value:
            raise RuntimeError(f"Bad partial copy of {name}")
    if not subprocess.run(["mdir", "-i", str(path), "::Output/ZETA.TXT"], capture_output=True).returncode:
        raise RuntimeError("Unexpected second copy at catalog limit")
    print("Explorer partial copy at catalog limit passed", flush=True)


def exercise_explorer_batch(folder, iso, kvm):
    folder.mkdir()
    path = fixture(folder, "batch", b"first")
    for name in ("Archive", "Output", "Source folder", "Source folder/Nested", "Source folder/Empty"):
        subprocess.run(["mmd", "-i", str(path), "::" + name], check=True)
    for suffix in ("1", "2"):
        subprocess.run(["mcopy", "-i", str(path), "-", f"::Archive/Spare{suffix}.txt"],
                       input=b"delete", check=True)
    data = {"Archive/NOTE.TXT": b"original", "ZETA.TXT": b"last",
            "Source folder/Nested/Very long filename.txt": b"nested", "Source folder/File.txt": b"top"}
    for name, content in data.items():
        subprocess.run(["mcopy", "-i", str(path), "-", "::" + name], input=content, check=True)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        def keys(*seq):
            for key in seq:
                send(f"sendkey {key} 80", 0.32)

        wait("disk D: format=Fat32 sectors=131072 mounted=true writable=true", timeout=3)
        open_computer(send)
        keys("home", "right", "ret", "end", "shift-left")
        point_at(send, 496, 192)  # Source folder
        send("sendkey ctrl 500", 0.12)
        click(send)
        send("screendump marked.ppm")
        point_at(send, 592, 120)
        click(send)
        send("screendump details.ppm")
        # A conflicting second item must also prevent the first item from being copied.
        keys("ctrl-c", "home", "ret", "ctrl-v")
        send("screendump conflict.ppm")
        keys("ret", "end", "shift-up", "shift-delete")
        send("screendump delete-pair.ppm")
        keys("tab", "ret", "backspace", "home", "down", "down", "ret", "home", "ret", "ctrl-v")
        send("screendump descendant.ppm")
        keys("ret", "backspace", "backspace", "home", "down", "ret", "ctrl-v")
        send("screendump pasted.ppm")
        keys("ctrl-shift-n", *"work", "ret", "end", "shift-up")
        send("screendump range.ppm")
        keys("ctrl-x", "home", "down", "ret", "ctrl-v")
        send("screendump moved.ppm")
        click(send)
        keys("ctrl-a", "shift-delete")
        send("screendump confirm.ppm")
        keys("ret", "backspace", "ctrl-a", "shift-delete")
        send("screendump nonempty.ppm")
        keys("ret")
        point_at_eject(send)
        click(send)
        send("screendump eject.ppm")
        wait("USB eject letter=68 status=0", timeout=3)

    desktop(folder, iso, kvm, True, devices, action)
    subprocess.run(["fsck.fat", "-n", str(path)], check=True)
    data["NOTE.TXT"] = b"first"
    for name, content in data.items():
        copies = [name]
        if name.startswith("Source folder/"):
            copies.append("Output/" + name)
        elif "/" not in name:
            copies.append("Output/work/" + name)
        for copy in copies:
            if subprocess.check_output(["mtype", "-i", str(path), "::" + copy]) != content:
                raise RuntimeError(f"Bad copy of {copy}")
    subprocess.run(["mdir", "-i", str(path), "::Output/Source folder/Empty/"], check=True)
    for name in ("Archive/Source folder", "Source folder/Empty/Source folder", "Output/NOTE.TXT",
                 "Output/ZETA.TXT", "Archive/Spare1.txt", "Archive/Spare2.txt"):
        if not subprocess.run(["mdir", "-i", str(path), "::" + name], capture_output=True).returncode:
            raise RuntimeError(f"Unexpected file or directory {name}")
    print("Explorer multi-selection, tree copy, conflicts and batch move passed", flush=True)


def exercise_explorer_scroll(folder, iso, kvm):
    folder.mkdir()
    path = fixture(folder, "scroll", b"first")
    fill_root(folder, path, 48, "Samples")
    original = digest(path)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        def keys(*seq):
            for key in seq:
                send(f"sendkey {key} 80", 0.4)

        def grid(name):
            send(f"screendump {name}.ppm", 0.3)
            pixels = (folder / f"{name}.ppm").read_bytes().split(b"\n", 3)[3]
            return [pixels[(y * 1024 + 280) * 3:(y * 1024 + 718) * 3] for y in range(168, 480)]

        wait("disk D: format=Fat32 sectors=131072 mounted=true writable=false", timeout=3)
        send("sendkey meta_l-e 80", 1)
        keys("home", "right", "ret")
        root = grid("root")
        keys("home", "ret")
        first = grid("first")
        keys("alt-left")
        if grid("back") != root or root == first:
            raise RuntimeError("Back did not restore the drive directory")
        keys("alt-right")
        if grid("forward") != first:
            raise RuntimeError("Forward did not restore the subdirectory")
        # Rebuild the tree at the drive, then expand it and select Samples
        # without touching the file view. Enter returns focus to the files.
        keys("backspace", "f5", "shift-tab", "right", "right", "ret")
        if grid("tree") != first:
            raise RuntimeError("The Folders pane did not navigate to Samples")
        keys("home")
        selected = grid("selected")
        keys("end")
        if grid("end") == selected:
            raise RuntimeError("End did not reveal the last item")
        keys("ctrl-f", *"f000", "ret", "esc")
        if grid("found") != selected:
            raise RuntimeError("Find did not reveal and select F000.TXT")
        keys("end")
        keys("home")
        if grid("home") != selected:
            raise RuntimeError("Home did not restore the first selection")
        keys("delete", "f2", "ctrl-shift-n")
        if grid("protected") != selected:
            raise RuntimeError("Write action enabled on a protected drive")
        point_at_eject(send)
        click(send)
        wait("USB eject letter=68 status=0", timeout=3)

    desktop(folder, iso, kvm, False, devices, action)
    if digest(path) != original:
        raise RuntimeError("Protected Explorer fixture changed")
    print("Explorer tree, history, find, scrolling and read-only commands passed", flush=True)


def exercise_space(folder, iso, kvm, probe):
    folder.mkdir()
    path = fixture(folder, "space", b"first", mib=128, spc=2)
    subprocess.run(["mcopy", "-i", str(path), str(probe), "::BIG.EXE"], check=True)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        wait("disk D: format=Fat32 sectors=262144 mounted=true writable=true", timeout=3)
        run_probe(folder, send, wait)

    desktop(folder, iso, kvm, True, devices, action)
    subprocess.run(["fsck.fat", "-n", str(path)], check=True)
    if subprocess.check_output(["mtype", "-i", str(path), "::NOTE.TXT"]) != b"first":
        raise RuntimeError("The space probe changed the file contents")
    print("Win32 and native volume space, allocation and attribute checks passed", flush=True)


def exercise_attributes(folder, iso, kvm):
    folder.mkdir()
    content = b"x" * 1537
    path = fixture(folder, "flags", content, mib=128, spc=2)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def snapshot(expected):
        # Independently count the valid FAT entries, excluding the two
        # reserved indices, the final partial cluster and table padding.
        with path.open("rb") as f:
            boot = f.read(512)
            reserved = int.from_bytes(boot[14:16], "little")
            fat = int.from_bytes(boot[36:40], "little")
            heap = reserved + boot[16] * fat
            count = (int.from_bytes(boot[32:36], "little") - heap) // boot[13]
            f.seek(reserved * 512 + 8)
            free = sum((n & 0x0fffffff) == 0 for n in unpack(f"<{count}I", f.read(count * 4)))
            root = int.from_bytes(boot[44:48], "little")
            f.seek((heap + (root - 2) * boot[13]) * 512)
            slots = f.read(512 * boot[13])
            entry = next(slots[i:i+32] for i in range(0, len(slots), 32) if slots[i:i+11] == b"NOTE    TXT")
            if entry[11] != expected:
                raise RuntimeError(f"Expected attributes {expected:#x}, found {entry[11]:#x}")
            print(f"FAT32 total={count * 1024} free={free * 1024} flags={entry[11]:#x}", flush=True)
            return free, entry[:11] + entry[12:]

    def run(send, wait, reset):
        def keys(*seq):
            for key in seq:
                send(f"sendkey {key} 80", 0.4)

        def press(x, y):
            point_at(send, x, y)
            click(send)

        wait("disk D: format=Fat32 sectors=262144 mounted=true writable=true", timeout=3)
        open_computer(send)
        keys("end", "alt-ret")
        send("screendump space.ppm")
        keys("esc", "ret")
        if reset:
            keys("ctrl-h")
        keys("end", "alt-ret")
        send("screendump before.ppm")
        press(432, 480)  # Read-only
        press(536, 480)  # Hidden
        if not reset:
            press(640, 480)  # Archive
            send("screendump changed.ppm")
            press(688, 536)  # Apply
            send("screendump applied.ppm")
            press(536, 480)
            press(600, 536)  # Cancel only the pending change.
            # The saved Hidden flag must remove the icon on dismissal.
            send("screendump dismissed.ppm", 0.4)
            keys("f5")
            send("screendump filtered.ppm", 0.4)
            keys("ctrl-h")
            send("screendump shown.ppm", 0.4)

            def icon(name):
                pixels = (folder / f"{name}.ppm").read_bytes().split(b"\n", 3)[3]
                return b"".join(pixels[(y * 1024 + 260) * 3:(y * 1024 + 345) * 3]
                                for y in range(190, 256))

            if icon("dismissed") != icon("filtered") or icon("filtered") == icon("shown"):
                raise RuntimeError("Properties did not immediately filter the hidden file")
        else:
            press(512, 536)  # OK, clearing the last flags.
        keys("f5", "end", "alt-ret")
        send("screendump reopened.ppm")
        keys("esc")
        if reset:
            keys("end", "ctrl-c", "ctrl-shift-n", *"work", "ret", "ret", "ctrl-v")
            send("screendump copy.ppm")
            keys("backspace", "backspace", "end", "alt-ret")
            send("screendump allocated.ppm")
            keys("esc")
        point_at_eject(send)
        click(send)
        send("screendump eject.ppm")
        wait("USB eject letter=68 status=0", timeout=3)

    initial, original = snapshot(32)
    for reset in (False, True):
        base = folder.parent / "reset" if reset else folder
        if reset:
            base.mkdir()
        desktop(base, iso, kvm, True, devices, lambda send, wait, edit: run(send, wait, reset))
        subprocess.run(["fsck.fat", "-n", str(path)], check=True)
        free, record = snapshot(0 if reset else 3)
        if record != original or free != initial - (3 if reset else 0):
            raise RuntimeError("Unexpected directory or allocation changes")
        if subprocess.check_output(["mtype", "-i", str(path), "::NOTE.TXT"]) != content:
            raise RuntimeError("File data changed")
    if subprocess.check_output(["mtype", "-i", str(path), "::work/NOTE.TXT"]) != content:
        raise RuntimeError("Copy data changed")
    print("Explorer Apply, Cancel, remount, OK, copy and space checks passed", flush=True)


def exercise_drag(folder, iso, kvm):
    folder.mkdir()
    path = fixture(folder, "drag", b"first")
    subprocess.run(["mmd", "-i", str(path), "::Archive", "::Inbox"], check=True)
    for name, data in [("Second.txt", b"second"), ("Third.txt", b"clipboard")]:
        subprocess.run(["mcopy", "-i", str(path), "-", "::" + name], input=data, check=True)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        def keys(*seq):
            for key in seq:
                send(f"sendkey {key} 80", 0.4)

        def capture(name):
            send(f"screendump {name}.ppm", 0.25)
            pixels = (folder / f"{name}.ppm").read_bytes().split(b"\n", 3)[3]
            return b"".join(pixels[(y * 1024 + 86) * 3:(y * 1024 + 550) * 3]
                            for y in range(498, 512))

        def drag(name, x, y, dx, dy, copy=False, cancel=False):
            point_at(send, x, y)
            send("mouse_button 1")
            status = capture(name + "-press")
            if copy:
                send("sendkey ctrl 1400", 0.12)
            for _ in range(2):
                send(f"mouse_move {dx // 4} {dy // 4}", 0.15)
            target = capture(name + "-target")
            if target == status:
                raise RuntimeError(f"No drop feedback during {name}")
            if cancel:
                send("sendkey ctrl 900", 0.25)
                if capture("stationary-copy") == target:
                    raise RuntimeError("Ctrl did not switch to copy over a stationary target")
                time.sleep(0.7)
                if capture("stationary-move") != target:
                    raise RuntimeError("Releasing Ctrl did not restore move feedback")
                keys("esc")
            send("mouse_button 0", 1.1)
            if capture(name + "-release") != status and cancel:
                raise RuntimeError("Cancel left drag feedback active")

        wait("disk D: format=Fat32 sectors=131072 mounted=true writable=true", timeout=3)
        open_computer(send)
        keys("end", "ret", "end", "ctrl-c")  # Third.txt
        drag("cancel", 496, 192, -88, 0, cancel=True)
        drag("copy", 496, 192, -172, 0, copy=True)
        drag("conflict", 496, 192, -172, 0)
        keys("ret", "home", "ret", "ctrl-v")
        capture("clipboard")
        keys("backspace")
        point_at(send, 592, 120)
        click(send)
        keys("home", "down", "down", "shift-down")
        # Press the Type cell in the selected pair and move both to Inbox.
        # Two five-unit deltas get the same 2x pointer gain as longer drags.
        drag("move", 592, 224, 0, -20)
        keys("ret")
        capture("inbox")
        drag("parent", 592, 208, -404, -88)
        keys("backspace")
        capture("returned")
        keys("ret")
        capture("reopened")
        drag("empty", 592, 192, 0, 80)
        point_at_eject(send)
        click(send)
        wait("USB eject letter=68 status=0", timeout=3)

    desktop(folder, iso, kvm, True, devices, action)
    subprocess.run(["fsck.fat", "-n", str(path)], check=True)
    for name, data in [("Archive/NOTE.TXT", b"first"), ("Inbox/NOTE.TXT", b"first"),
                       ("Second.txt", b"second"), ("Third.txt", b"clipboard"),
                       ("Archive/Third.txt", b"clipboard")]:
        if subprocess.check_output(["mtype", "-i", str(path), "::" + name]) != data:
            raise RuntimeError(f"Wrong contents of {name}")
    for name in ("NOTE.TXT", "Inbox/Second.txt", "Archive/Second.txt"):
        if not subprocess.run(["mdir", "-a", "-i", str(path), "::" + name], capture_output=True).returncode:
            raise RuntimeError(f"Unexpected file {name}")
    print("Explorer drag cancellation, copy, collision, clipboard, batch move and parent passed", flush=True)


def exercise_sort(folder, iso, kvm):
    import os

    folder.mkdir()
    path = fixture(folder, "sort", b"first")
    subprocess.run(["mmd", "-i", str(path), "::Archive"], check=True)
    files = {"Alpha.bmp": b"a" * 12345, "Zebra.wav": b"z" * 512,
             "Secret.txt": b"hidden", "Archive/Nested.txt": b"keep me"}
    for name, data in files.items():
        source = folder / Path(name).name
        source.write_bytes(data)
        # Modification order differs from both name and size.
        stamp = 1609459200 if name == "Zebra.wav" else 1640995200
        os.utime(source, (stamp, stamp))
        subprocess.run(["mcopy", "-m", "-i", str(path), str(source), "::" + name], check=True)
    for name in ("Secret.txt", "Archive/Nested.txt"):
        subprocess.run(["mattrib", "-i", str(path), "+h", "::" + name], check=True)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        def keys(*seq):
            for key in seq:
                send(f"sendkey {key} 80", 0.4)

        def press(x, y):
            point_at(send, x, y)
            click(send)

        def capture(name):
            send(f"screendump {name}.ppm", 0.35)
            pixels = (folder / f"{name}.ppm").read_bytes().split(b"\n", 3)[3]
            # Compare the same name cells across permutations, excluding
            # the pointer, header, size and date text.
            return [b"".join(pixels[(y * 1024 + 86) * 3:(y * 1024 + 225) * 3]
                             for y in range(top, top + 16))
                    for top in range(183, 263, 16)]

        def separator(name):
            pixels = (folder / f"{name}.ppm").read_bytes().split(b"\n", 3)[3]
            return pixels[(169 * 1024 + 250) * 3:(169 * 1024 + 290) * 3]

        wait("disk D: format=Fat32 sectors=131072 mounted=true writable=true", timeout=3)
        open_computer(send)
        press(320, 120)  # Hide the tree to expose all five columns.
        press(592, 120)
        capture("drives")
        keys("end", "ret")
        original = capture("details")
        keys("ctrl-h")
        shown = capture("shown")
        keys("ctrl-h")
        if capture("hidden") != original or shown == original:
            raise RuntimeError("Ctrl+H did not toggle hidden items")
        archive, alpha, note, zebra, blank = original
        if shown[:3] != original[:3] or shown[4] != zebra or shown[3] == blank:
            raise RuntimeError("Wrong rows after showing hidden items")
        point_at(send, 280, 168)
        send("mouse_button 1")
        send("mouse_move -8 0")
        send("mouse_button 0", 0.4)
        point_at(send, 552, 168)
        if capture("resized") != original or separator("resized") == separator("details"):
            raise RuntimeError("Name column did not resize independently of sorting")
        click(send)
        if capture("modified") != [archive, zebra, alpha, note, blank]:
            raise RuntimeError("Date Modified order is wrong")
        press(312, 168)  # Size ascending
        if capture("ascending") != [archive, note, zebra, alpha, blank]:
            raise RuntimeError("Size header did not sort numerically")
        if separator("ascending") != separator("resized"):
            raise RuntimeError("Sorting lost the resized column width")
        keys("end")  # Alpha.bmp, using numeric sizes
        click(send)  # Size descending, keep Alpha.bmp selected
        descending = capture("descending")
        if descending[0] != archive or descending[2:] != [zebra, note, blank]:
            raise RuntimeError("Descending order or selected row is wrong")
        keys("f5")
        if capture("refresh") != descending:
            raise RuntimeError("Refresh changed sort or selection")
        press(592, 120)
        capture("icons")
        press(152, 88)
        capture("menu")
        send("mouse_move 25 62")  # Sort by Type
        click(send)
        capture("type-icons")
        press(592, 120)
        by_type = capture("type")
        if by_type[:2] != [archive, zebra] or by_type[3:] != [note, blank]:
            raise RuntimeError("The View menu did not reorder the icons by type")
        press(152, 88)
        send("mouse_move 26 102")  # Show Hidden Files
        click(send)
        send("mouse_move 90 0")
        if capture("menu-shown")[4] != shown[3]:
            raise RuntimeError("The View menu did not show the hidden file")
        keys("ctrl-h")
        if capture("menu-hidden") != by_type:
            raise RuntimeError("Filtering lost the active sort or selection")
        press(592, 120)
        keys("ctrl-c", "ctrl-shift-n", *"work", "ret", "ret", "ctrl-v")
        capture("single")
        keys("backspace", "ctrl-a", "ctrl-c", "ctrl-shift-n", *"all", "ret", "ret", "ctrl-v")
        capture("all")
        point_at_eject(send)
        click(send)
        wait("USB eject letter=68 status=0", timeout=3)

    desktop(folder, iso, kvm, True, devices, action)
    subprocess.run(["fsck.fat", "-n", str(path)], check=True)
    for name in ("work/Alpha.bmp", "all/Archive/Nested.txt", "all/Zebra.wav"):
        if subprocess.check_output(["mtype", "-i", str(path), "::" + name]) != files[name.split("/", 1)[1]]:
            raise RuntimeError(f"Wrong contents of {name}")
    if not subprocess.run(["mdir", "-a", "-i", str(path), "::all/Secret.txt"], capture_output=True).returncode:
        raise RuntimeError("Select All included a filtered item")
    print("Explorer sort, selection, hidden items and folder copy passed", flush=True)


def exercise_properties(folder, iso, kvm):
    import datetime
    import os

    folder.mkdir()
    path = fixture(folder, "props", b"first")
    fill_root(folder, path, 96, "Samples")
    subprocess.run(["mmd", "-i", str(path), "::Samples/Nested"], check=True)
    subprocess.run(["mcopy", "-i", str(path), "-", "::Samples/Nested/data.bin"],
                   input=b"x" * 2048, check=True)
    doc = folder / "Quarterly report.txt"
    doc.write_bytes(b"r" * 12345)
    stamp = datetime.datetime(2024, 2, 29, 13, 14, 16).timestamp()
    os.utime(doc, (stamp, stamp))
    subprocess.run(["mcopy", "-m", "-i", str(path), str(doc), "::/"], check=True)
    subprocess.run(["mattrib", "-i", str(path), "+r", "+h", "::" + doc.name], check=True)
    before = digest(path)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        def keys(*seq):
            for key in seq:
                send(f"sendkey {key} 80", 0.4)

        def capture(name):
            send(f"screendump {name}.ppm", 0.3)
            # Check the left edge of the dialog, outside the narrower
            # message box a failed metadata query would display.
            return region(name, 281, 311, 275, 485)

        def region(name, left, right, top, bottom):
            pixels = (folder / f"{name}.ppm").read_bytes().split(b"\n", 3)[3]
            return b"".join(pixels[(y * 1024 + left) * 3:(y * 1024 + right) * 3]
                            for y in range(top, bottom))

        def metadata(name):
            return region(name, 295, 724, 325, 505)

        def inspect(name, close="esc"):
            base = capture(name + "-before")
            keys("alt-ret")
            time.sleep(0.65)
            if capture(name) == base:
                raise RuntimeError(f"No {name} properties window")
            keys(close)
            if capture(name + "-after") != base:
                raise RuntimeError(f"Did not return to the same selection after {name}")

        wait("disk D: format=Fat32 sectors=131072 mounted=true writable=false", timeout=3)
        open_computer(send)
        keys("home")
        inspect("system")
        keys("right")
        inspect("drive")
        keys("ret", "ctrl-h", "home")
        inspect("folder", "ret")
        send("sendkey alt-ret 45", 0.08)
        keys("esc")
        if capture("early-close") != region("folder-before", 281, 311, 275, 485):
            raise RuntimeError("The folder dialog did not dismiss promptly")
        keys("end")
        inspect("file", "alt-f4")
        keys("ctrl-a")
        inspect("selection")
        keys("end")
        # Right-click the report and choose Properties with the mouse.
        for _ in range(4):
            send("mouse_move 58 23", 0.1)
        send("mouse_button 2", 0.1)
        send("mouse_button 0", 0.5)
        send("mouse_move 29 64", 0.4)
        capture("menu")
        click(send)
        send("mouse_move 0 -45", 0.2)
        capture("mouse")
        if metadata("mouse") != metadata("file"):
            raise RuntimeError("The context menu did not open the same report properties")
        for _ in range(2):
            send("mouse_move 29 72", 0.15)
        click(send)
        if capture("clicked") != region("file-before", 281, 311, 275, 485):
            raise RuntimeError("Clicking OK did not dismiss Properties")
        # Switch to Details and invoke the same command from the list.
        for _ in range(6):
            send("mouse_move -90 -90", 0.07)
        for _ in range(4):
            send("mouse_move 74 15", 0.09)
        click(send)
        keys("end")
        inspect("details")
        if metadata("details") != metadata("file"):
            raise RuntimeError("Details and Large Icons showed different properties")
        point_at_eject(send)
        click(send)
        wait("USB eject letter=68 status=0", timeout=3)

    desktop(folder, iso, kvm, False, devices, action)
    if digest(path) != before:
        raise RuntimeError("Properties changed the disk")
    print("Explorer properties, dismissal and safe eject passed", flush=True)


def exercise_recycle(folder, iso, kvm):
    folder.mkdir()
    path = fixture(folder, "recycle", b"first")
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]
    long_name = "The long file name example.txt"

    def add(name, value):
        subprocess.run(["mcopy", "-i", str(path), "-", "::" + name], input=value, check=True)

    def verify(name, value):
        if subprocess.check_output(["mtype", "-i", str(path), "::" + name]) != value:
            raise RuntimeError(f"Wrong contents of {name}")

    def listing(name):
        return subprocess.check_output(["mdir", "-b", "-i", str(path), "::" + name]).decode().splitlines()

    for name in ("Archive", "Trash"):
        subprocess.run(["mmd", "-i", str(path), "::" + name, f"::{name}/Nested"], check=True)
        add(f"{name}/Nested/NOTE.TXT", name.encode())
    add(long_name, b"example")

    def run(send, wait, reload, locked=False):
        def keys(*seq):
            for key in seq:
                send(f"sendkey {key} 80", 0.35)

        letter = "E" if reload else "D"
        writable = str(not locked).lower()
        wait(f"disk {letter}: format=Fat32 sectors=131072 mounted=true writable={writable}", timeout=3)
        if not reload and not locked:
            open_computer(send)
            keys("home", "right", "ret", "ctrl-a", "delete")
            send("screendump confirm.ppm")
            keys("ret", "delete", "tab", "ret")
            send("screendump removed.ppm")
        point_at(send, 48, 256)
        for _ in range(2):
            send("mouse_button 1", 0.06)
            send("mouse_button 0", 0.08)
        time.sleep(0.8)
        keys("home")
        send("screendump bin.ppm")
        if reload:
            keys("alt-ret")
            send("screendump properties.ppm")
            keys("esc")
        if locked:
            keys("ret", "delete", "ctrl-a", "delete")
            point_at(send, 520, 120)
            click(send)
            send("screendump blocked.ppm")
        elif not reload:
            point_at(send, 400, 120)
            click(send)
            send("screendump restore.ppm")
            keys("tab", "ret", "f5")
            send("screendump restored.ppm")
        else:
            point_at(send, 624, 120)
            click(send)
            send("screendump details.ppm")
            click(send)
            keys("right", "ret", "tab", "ret")
            send("screendump collision.ppm")
            keys("ret", "end", "ret", "tab", "ret")
            send("screendump recovered.ppm")
            point_at(send, 520, 120)
            click(send)
            send("screendump empty-confirm.ppm")
            keys("ret")
            click(send)
            keys("tab", "ret", "f5")
            send("screendump empty.ppm")
        keys("backspace", "end", "ret")
        send("screendump files.ppm")
        point_at_eject(send)
        click(send)
        send("screendump eject.ppm")
        wait(f"USB eject letter={ord(letter)} status=0", timeout=3)

    desktop(folder, iso, kvm, True, devices, lambda send, wait, edit: run(send, wait, False))
    subprocess.run(["fsck.fat", "-n", str(path)], check=True)
    verify("Archive/Nested/NOTE.TXT", b"Archive")
    if len(listing("")) != 2 or len(listing("DEADOS.BIN/")) != 7:
        raise RuntimeError("Expected one restored folder and three recycled items")
    locked = folder.parent / "locked"
    locked.mkdir()
    original = digest(path)
    desktop(locked, iso, kvm, False, devices, lambda send, wait, edit: run(send, wait, False, True))
    if digest(path) != original:
        raise RuntimeError("The read-only bin changed")
    add("NOTE.TXT", b"new")
    add("DEADOS.BIN/OTHER", b"unrelated")
    add("DEADOS.BIN/IFFFFFFF", b"DeadOS Recycle Bin 1\nF..\\NOTE.TXT\n")
    add("DEADOS.BIN/RFFFFFFF", b"invalid")
    reload = folder.parent / "reload"
    reload.mkdir()
    # Occupy D: so that the original drive is now E:. An unrelated
    # DEADOS.BIN directory on D: must not be used as a recovery store.
    other = fixture(reload, "other", b"sibling")
    subprocess.run(["mmd", "-i", str(other), "::DEADOS.BIN"], check=True)
    subprocess.run(["mcopy", "-i", str(other), "-", "::DEADOS.BIN/OTHER"], input=b"other", check=True)
    before = digest(other)
    changed = ["-drive", f"if=none,id=other,file={other},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=other",
               "-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=b,bus=hc.0,port=4,drive=stick"]
    desktop(reload, iso, kvm, True, changed, lambda send, wait, edit: run(send, wait, True))
    if digest(other) != before:
        raise RuntimeError("The previous drive letter's new disk changed")
    subprocess.run(["fsck.fat", "-n", str(path)], check=True)
    verify("NOTE.TXT", b"new")
    verify(long_name, b"example")
    verify("Archive/Nested/NOTE.TXT", b"Archive")
    verify("DEADOS.BIN/OTHER", b"unrelated")
    verify("DEADOS.BIN/RFFFFFFF", b"invalid")
    if len(listing("")) != 4 or len(listing("DEADOS.BIN/")) != 4:
        raise RuntimeError("Expected only the format marker and unrelated records in the store")
    print("Explorer recycle, folder restore, remount, conflict and empty passed", flush=True)


def exercise_explorer(folder, iso, kvm):
    folder.mkdir()
    path = fixture(folder, "explorer", b"first")
    subprocess.run(["mmd", "-i", str(path), "::Archive"], check=True)
    for name in ("Picture.bmp", "Song.wav", "Test.exe", "The long file name example.txt"):
        subprocess.run(["mcopy", "-i", str(path), "-", "::" + name], input=b"example", check=True)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        def keys(*seq):
            for key in seq:
                send(f"sendkey {key} 80", 0.35)

        def pane(name):
            # Compare the contents below the toolbar with the pointer outside.
            pixels = (folder / f"{name}.ppm").read_bytes().split(b"\n", 3)[3]
            return [pixels[(y * 1024 + 86) * 3:(y * 1024 + 720) * 3] for y in range(190, 450)]

        wait("disk D: format=Fat32 sectors=131072 mounted=true writable=true", timeout=3)
        open_computer(send)
        send("screendump root.ppm")
        keys("home")
        send("screendump boot-volume.ppm")
        # Select the second drive icon. Open it through its context menu.
        for _ in range(3):
            send("mouse_move 60 30", 0.1)
        click(send)
        send("screendump drive.ppm")
        send("mouse_button 2")
        send("mouse_button 0", 0.5)
        send("screendump menu.ppm")
        keys("down", "ret")
        point_at(send, 592, 120)
        send("screendump files.ppm")
        click(send)
        send("screendump details.ppm")
        click(send)
        send("screendump icons.ppm")
        if pane("details") == pane("files") or pane("icons") != pane("files"):
            raise RuntimeError("The toolbar did not toggle between Details and Large Icons")
        keys("home", "right", "ctrl-c", "home", "ret", "ctrl-v")
        send("screendump copied.ppm")
        keys("ctrl-v")
        send("screendump collision.ppm")
        keys("ret", "f2")
        send("screendump rename.ppm")
        keys(*"saved", "dot", *"txt", "ret")
        send("screendump saved.ppm")
        keys("ctrl-shift-n", *"work", "ret")
        send("screendump created.ppm")
        keys("end", "ctrl-x", "home", "ret", "ctrl-v")
        send("screendump moved.ppm")
        keys("delete")
        send("screendump delete.ppm")
        keys("ret")  # No is the default.
        keys("backspace", "backspace", "end", "shift-delete", "tab", "ret")
        send("screendump removed.ppm")
        point_at_eject(send)
        click(send)
        send("screendump eject.ppm")
        wait("USB eject letter=68 status=0", timeout=3)

    desktop(folder, iso, kvm, True, devices, action)
    subprocess.run(["fsck.fat", "-n", str(path)], check=True)
    for name in ("Archive/NOTE.TXT", "Archive/saved.txt", "The long file name example.txt"):
        if not subprocess.run(["mdir", "-i", str(path), "::" + name], capture_output=True).returncode:
            raise RuntimeError(f"Unexpected file {name}")
    for name in ("NOTE.TXT", "Archive/work/saved.txt"):
        if subprocess.check_output(["mtype", "-i", str(path), "::" + name]) != b"first":
            raise RuntimeError(f"Wrong contents of {name}")
    print("Explorer views, copy, rename, mkdir, move, delete and eject passed", flush=True)


def exercise_unicode(folder, iso, kvm, probe):
    folder.mkdir()
    path = fixture(folder, "unicode", b"first")
    subprocess.run(["mcopy", "-i", str(path), str(probe), "::BIG.EXE"], check=True)
    subprocess.run(["mcopy", "-i", str(path), "-", "::source-\u65e5\u672c\u8a9e.txt"],
                   input=b"input", check=True)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        wait(f"disk D: format=Fat32 sectors=131072 mounted=true writable={str(write).lower()}", timeout=3)
        run_probe(run, send, wait)

    for phase, write in (("create", True), ("remount", True), ("protected", False)):
        run = folder.parent / phase
        run.mkdir()
        before = digest(path)
        desktop(run, iso, kvm, write, devices, action)
        subprocess.run(["fsck.fat", "-n", str(path)], check=True)
        # mtools versions differ in how they present surrogate pairs.
        if subprocess.check_output(["mtype", "-i", str(path), "::CAF___~1/ABCDEF~1.TXT"]) != b"hello":
            raise RuntimeError("Incorrect bytes through Unicode file's short aliases")
        for alias in ("XXXXXX~1.TXT", "R_SUM_~1.TXT"):
            if subprocess.check_output(["mtype", "-i", str(path), "::" + alias]) != b"":
                raise RuntimeError(f"Unexpected data in {alias}")
        if not write and digest(path) != before:
            raise RuntimeError("Read-only remount changed the disk")
    print("USB FAT32 Unicode, alias, path conversion and remount checks passed", flush=True)


def exercise_move(folder, iso, kvm, probe):
    folder.mkdir()
    content = b"moved" + hashlib.shake_256(b"FAT32 move").digest(65536)
    path = fixture(folder, "move", content)
    subprocess.run(["mcopy", "-i", str(path), str(probe), "::BIG.EXE"], check=True)
    # Leave only one free slot in Inbox so that the inserted long name
    # spans a cluster boundary and is removed again on the second move.
    fill_root(folder, path, 13, "Inbox")
    for directory in ("Archive", "Archive/Inner"):
        subprocess.run(["mmd", "-i", str(path), "::" + directory], check=True)
    # Exercise same-directory and cross-directory replacement. Import a
    # target large enough to have a separate cache index, then open both
    # targets in the guest before replacing them.
    for name, prefix, size in [("OLD.TXT", b"first", 1048577),
                               ("Archive/Inner/final report.txt", b"other", 4097)]:
        subprocess.run(["mcopy", "-i", str(path), "-", "::" + name],
                       input=prefix.ljust(size, b"."), check=True)
    used = "Archive/Inner/USED.TXT"
    subprocess.run(["mcopy", "-i", str(path), "-", "::" + used], input=b"keep", check=True)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def chain(name):
        output = subprocess.check_output(["mshowfat", "-i", str(path), "::" + name])
        runs = re.findall(rb"<[^>]+>", output)
        if not runs:
            raise RuntimeError(f"No cluster chain for {name}")
        return runs

    def action(send, wait, edit):
        wait(f"disk D: format=Fat32 sectors=131072 mounted=true writable={str(write).lower()}", timeout=3)
        run_probe(run, send, wait)

    original = chain("NOTE.TXT")
    stored = "Inbox/Stored reports"
    saved = stored + "/Inner/final report.txt"
    folders = {"Archive", stored, "Restored"}
    names = {"NOTE.TXT", "OLD.TXT", "Inbox/intermediate name.txt", "BACK.TXT"}
    names.update(parent + "/Inner/final report.txt" for parent in folders)
    for phase, write, parent, current in (("out", True, stored, saved),
                                          ("back", True, "Restored", "BACK.TXT"),
                                          ("protected", False, "Restored", "BACK.TXT")):
        run = folder.parent / phase
        run.mkdir()
        if not write:
            before = digest(path)
        desktop(run, iso, kvm, write, devices, action)
        subprocess.run(["fsck.fat", "-n", str(path)], check=True)
        for name in (names | folders) - {parent, current}:
            listing = subprocess.run(["mdir", "-i", str(path), "::" + name], capture_output=True)
            if listing.returncode == 0:
                raise RuntimeError(f"Stale name {name}")
        for name, data in [(current, content), (parent + "/Inner/USED.TXT", b"keep")]:
            if subprocess.check_output(["mtype", "-i", str(path), "::" + name]) != data:
                raise RuntimeError(f"Incorrect bytes in {name}")
        check_fill(run, path, 13, "Inbox")
        if chain(current) != original or (not write and digest(path) != before):
            raise RuntimeError("Unexpected allocation change or read-only write")
    print("USB FAT32 moves, replacements, cycle, open-handle and read-only checks passed", flush=True)


def exercise_throughput(folder, iso, kvm, probe):
    # A fresh guest and a different destination on every run. Only the
    # guest performance counter spans the copy, excluding UI and boot.
    folder.mkdir()
    size = 8 * 1024 * 1024 + 512
    data = hashlib.shake_256(b"DeadOS USB throughput").digest(size)
    for n in range(3):
        run = folder / f"sample{n}"
        run.mkdir()
        path = fixture(run, "bench", b"unchanged")
        subprocess.run(["mcopy", "-i", str(path), str(probe), "::BIG.EXE"], check=True)
        subprocess.run(["mcopy", "-i", str(path), "-", "::INPUT.BIN"], input=data, check=True)
        devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
                   "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

        def action(send, wait, edit):
            wait("disk D: format=Fat32 sectors=131072 mounted=true writable=true", timeout=3)
            run_probe(run, send, wait)

        desktop(run, iso, kvm, True, devices, action)
        subprocess.run(["fsck.fat", "-n", str(path)], check=True)
        for name in ("INPUT.BIN", "SAVED.BIN"):
            if subprocess.check_output(["mtype", "-i", str(path), "::" + name]) != data:
                raise RuntimeError(f"Incorrect bytes in {name}")
        raw = subprocess.check_output(["mtype", "-i", str(path), "::TIMES.BIN"])
        freq, read, write, total = unpack("<4q", raw)
        if min(freq, read, write) <= 0 or total < read + write:
            raise RuntimeError("Invalid performance counters")
        print(f"USB copy sample={n} bytes={size} frequency={freq} read={read} write={write} total={total} "
              f"read_MiBs={size * freq / read / 2**20:.3f} write_MiBs={size * freq / write / 2**20:.3f} "
              f"copy_ms={total * 1000 / freq:.3f}", flush=True)


def exercise_large(folder, iso, kvm, probe):
    folder.mkdir()
    path = fixture(folder, "large", b"unchanged", mib=96)
    subprocess.run(["mcopy", "-i", str(path), str(probe), "::BIG.EXE"], check=True)
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]
    edge = 8 * 1024 * 1024
    block = bytes((i * 37 + 17) & 255 for i in range(256))
    pages = [bytes(b ^ mask for b in block) * 16 for mask in range(256)]
    expected = bytearray().join(pages[(i & 255) ^ (i >> 8)] for i in range(4 * edge // 4096))
    for i in (edge - 1, edge, -1):
        expected[i] ^= 255

    def action(send, wait, edit):
        wait(f"disk D: format=Fat32 sectors=196608 mounted=true writable={str(write).lower()}", timeout=3)
        run_probe(run, send, wait)

    # Exercise eager writable import as well as the lazy read-only owner.
    for phase, write in (("large", True), ("import", True), ("readonly", False)):
        run = folder.parent / phase
        if run != folder:
            run.mkdir()
        if not write:
            before = digest(path)
        desktop(run, iso, kvm, write, devices, action)
        subprocess.run(["fsck.fat", "-n", str(path)], check=True)
        for name, data in [("LARGE.BIN", expected), ("NOTE.TXT", b"unchanged")]:
            if subprocess.check_output(["mtype", "-i", str(path), "::" + name]) != data:
                raise RuntimeError(f"Unexpected data in {name}")
        if not write and before != digest(path):
            raise RuntimeError("Read-only remount changed the disk")
    print("USB 32 MiB transfer, mapped edits, writable and read-only remounts passed", flush=True)


def point_at(send, x, y):
    # Re-anchor at the top left. The guest doubles these USB mouse deltas.
    for _ in range(6):
        send("mouse_move -90 -90", 0.08)
    for _ in range(4):
        send(f"mouse_move {x // 8} {y // 8}", 0.08)


def open_computer(send):
    for _ in range(6):
        send("mouse_move -90 -90", 0.08)
    send("mouse_move 24 13", 0.1)
    for _ in range(2):
        send("mouse_button 1", 0.06)
        send("mouse_button 0", 0.08)
    time.sleep(0.8)


def point_at_eject(send):
    point_at(send, 696, 144)


def select_drive(send):
    open_computer(send)
    send("sendkey home 80")
    send("sendkey right 80", 0.3)
    point_at_eject(send)


def click(send):
    send("mouse_button 1", 0.1)
    send("mouse_button 0", 0.7)


def exercise_tray(folder, iso, kvm, ehci):
    folder.mkdir()
    devices = []
    for name in ("first", "second", "third", "blank"):
        if name == "blank":
            path = folder / "blank.raw"
            with path.open("xb") as disk:
                disk.truncate(8 << 20)
        else:
            path = fixture(folder, name, b"example")
        devices += ["-drive", f"if=none,id={name},file={path},format=raw,readonly=on"]
    devices += ["-device", "usb-storage,id=a,bus=hc.0,port=3,drive=first"]

    def action(send, wait, edit):
        def check(name, present):
            time.sleep(0.7)
            send(f"screendump {name}.ppm", 0.4)
            pixels = (folder / f"{name}.ppm").read_bytes().split(b"\n", 3)[3]
            # One green LED per flash drive glyph, regardless of volume count.
            bar = pixels[-28 * 1024 * 3:]
            led = bytes([127, 255, 97]) * 3
            if bar.count(led) != int(present):
                raise RuntimeError(f"Incorrect USB tray icon count in {name}")
            return bar.find(led) // 3 % 1024

        mounted = wait("disk D: format=Fat32 sectors=131072 mounted=true")
        x = check("startup", True)
        point_at(send, x + 4, 752)
        click(send)
        point_at_eject(send)
        send("screendump selected.ppm", 0.4)
        click(send)
        ejected = wait("USB eject letter=68 status=0", mounted.end())
        check("ejected", False)
        send("sendkey ret 80", 0.5)
        send("device_del a", 0.7)
        send("device_add usb-storage,id=b,bus=hc.0,port=3,drive=second")
        wait("disk D: format=Fat32 sectors=131072 mounted=true", ejected.end())
        check("replug", True)
        send("device_add usb-storage,id=c,bus=hc.0,port=4,drive=third")
        both = wait("disk E: format=Fat32 sectors=131072 mounted=true")
        check("two", True)
        send("device_del b")
        removed = wait("USB storage removed", both.end())
        check("one-left", True)
        send("device_del c")
        wait("USB storage removed", removed.end())
        check("unplugged", False)
        send("device_add usb-storage,id=d,bus=hc.0,port=3,drive=blank")
        wait("disk D: format=Unknown sectors=16384 mounted=false")
        check("unmounted", False)

    desktop(folder, iso, kvm, False, devices, action, ehci)
    print("USB tray: startup, click, eject, hotplug and unmounted media passed", flush=True)


def exercise_partitions(folder, iso, kvm, scheme, opt_in=True, ehci=False):
    folder.mkdir()
    log = folder / "desktop.log"
    path = folder / "partitions.raw"
    start, size = 2048, 131072
    # The GPT target needs an extended allocation bitmap. Keep the
    # siblings small so that the host can compare every unrelated byte.
    target_size = 327680 if scheme == "gpt" else size
    sibling = start + target_size + 2048
    mismatch = sibling + size + 2048 if scheme == "gpt" else None
    with path.open("xb") as disk:
        disk.truncate(((mismatch or sibling) + size + 2048) * 512)
    kind, flags = ("c", "bootable") if scheme == "dos" else ("EBD0A0A2-B9E5-4433-87C0-68B6B72699C7", 'attrs="60"')
    table = (f"label: {scheme}\nstart={start}, size={target_size}, type={kind}\n"
             f"start={sibling}, size={size}, type={kind}, {flags}\n")
    if mismatch:
        table += f"start={mismatch}, size={size}, type={kind}\n"
    subprocess.run(["sfdisk", str(path)], input=table.encode(), check=True)
    first = fixture(folder, "first", b"before", start, mib=target_size // 2048)
    second = fixture(folder, "second", b"other volume", sibling)
    subprocess.run(["mcopy", "-i", str(second), str(ROOT / "target/user/winver.exe"), "::USBTEST.EXE"], check=True)
    volumes = [(start, first), (sibling, second)]
    if mismatch:
        # A plain Basic Data entry with an inconsistent BPB must fall
        # back to read-only without revoking writes on the first volume.
        volumes.append((mismatch, fixture(folder, "mismatch", b"wrong offset", mismatch - 1)))
    with path.open("r+b") as disk:
        for lba, volume in volumes:
            disk.seek(lba * 512)
            disk.write(volume.read_bytes())

    def outside():
        with path.open("rb") as disk:
            result = hashlib.sha256(disk.read(start * 512))
            disk.seek((start + target_size) * 512)
            result.update(disk.read())
            return result.digest()

    original = outside()
    replacement = fixture(folder, "replug", b"replacement")
    devices = ["-drive", f"if=none,id=stick,file={path},format=raw",
               "-drive", f"if=none,id=another,file={replacement},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick"]

    def action(send, wait, edit):
        rw = str(opt_in).lower()
        wait(f"disk D: format=Fat32 sectors={target_size} mounted=true writable={rw} partition=true", timeout=3)
        wait(f"disk E: format=Fat32 sectors={size} mounted=true writable=false partition=true", timeout=3)
        if mismatch:
            wait(f"disk F: format=Fat32 sectors={size} mounted=true writable=false partition=true", timeout=3)
        if opt_in:
            edit("first", "saved")
        start_log = len(log.read_text(errors="replace"))
        open_run(send, wait, start_log)
        keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot"}
        for c in r"e:\usbtest.exe":
            send(f"sendkey {keys.get(c, c)} 60", 0.17)
        send("sendkey ret 80", 1)
        pid = wait(r"desktop PE role=4 pid=(\d+) ", start_log).group(1)
        select_drive(send)
        send(f"screendump {scheme}-selected.ppm")
        click(send)
        send(f"screendump {scheme}-busy.ppm")
        wait("USB eject letter=68 status=32", start_log, 3)
        busy = log.read_text(errors="replace")[start_log:]
        if "USB storage removed" in busy or "FAT map D released" in busy:
            raise RuntimeError("Retired a busy device")
        send("sendkey ret 80", 0.7)
        # Winver is behind My Computer with its Close button visible.
        point_at(send, 448, 56)
        click(send)
        point_at_eject(send)
        send(f"screendump {scheme}-retry.ppm")
        wait(f"desktop process exited pid={pid} status=0 mappings_retired=true", start_log, 3)
        click(send)
        send(f"screendump {scheme}-safe.ppm")
        mask = 7 if mismatch else 3
        retired = wait(f"USB storage removed .*letters={mask:#x}", start_log, 3)
        wait("USB eject letter=68 status=0", retired.end(), 3)
        if scheme == "gpt" and opt_in:
            wait("FAT map D released pages=", start_log, 3)
        send("sendkey ret 80", 1)
        send(f"screendump {scheme}-after.ppm")
        if "disk D:" in log.read_text(errors="replace")[retired.end():]:
            raise RuntimeError("Ejected media remounted before disconnect")
        if not opt_in:
            send("sendkey home 80", 0.4)
            click(send)
            send("screendump fixed-drive.ppm")
            wait("USB eject letter=67 status=50", retired.end(), 3)
            send("sendkey ret 80", 0.6)
        send("device_del a", 0.8)
        send("device_add usb-storage,id=b,bus=hc.0,port=3,drive=another")
        wait(f"disk D: format=Fat32 sectors={size} mounted=true writable={rw} partition=false", retired.end())

    desktop(folder, iso, kvm, opt_in, devices, action, ehci)
    if outside() != original:
        raise RuntimeError("Changes outside the FAT32 extent")
    with path.open("rb") as disk:
        disk.seek(start * 512)
        data = disk.read(target_size * 512)
    if not opt_in and data != first.read_bytes():
        raise RuntimeError("Default mount changed partition bytes")
    saved = folder / "saved.raw"
    saved.write_bytes(data)
    subprocess.run(["fsck.fat", "-n", str(saved)], check=True)
    if subprocess.check_output(["mtype", "-i", str(saved), "::NOTE.TXT"]) != (b"saved" if opt_in else b"before"):
        raise RuntimeError("Unexpected partition data")
    print(f"USB {scheme} opt_in={opt_in}: boundaries, busy, eject and replug passed", flush=True)


class WritePeer(Storage):
    """Only modify an in-memory copy, including when a write loses its status."""
    def __init__(self, stream, image, failure, batch_size):
        super().__init__(stream, image, None)
        self.batch_size = batch_size
        self.faults = {}
        self.inject = failure
        self.writes = self.flushes = 0
        self.injected = False

    def bulk(self, ep, length, payload):
        if self.injected and self.inject != "probe":
            raise RuntimeError("Additional bulk traffic after ambiguous write or flush")
        if self.phase == "write":
            if ep != 2 or length != self.count or len(payload) != length:
                raise RuntimeError("Wrong Data-Out length")
            self.image[self.offset:self.offset+length] = payload
            self.writes += 1
            self.phase = "status"
            if self.inject == "write" or (self.inject == "batch" and length == self.batch_size):
                self.fault = "bad tag"
            return 0, b""
        if self.phase == "command" and len(payload) == 31 and payload[15] in (0x1a, 0x2a, 0x35):
            self.tag, count = unpack("<II", payload[4:12])
            self.fault = None
            self.data = b""
            if ep != 2 or payload[:4] != b"USBC":
                raise RuntimeError("Bad command")
            if payload[15] == 0x1a:
                if count != 4 or payload[12] != 128 or payload[15:21] != bytes([26, 8, 63, 0, 4, 0]):
                    raise RuntimeError("Bad MODE SENSE")
                self.phase = "data"
                self.data = bytes([3, 0, 0, 0])
            elif payload[15] == 0x35:
                if count or payload[12] or any(payload[16:25]):
                    raise RuntimeError("Bad SYNCHRONIZE CACHE")
                self.phase = "status"
                self.flushes += 1
                if (self.inject == "probe" or (self.writes and self.inject == "flush")
                        or (self.flushes > 1 and self.inject == "eject")):
                    self.fault = "command failed"
            else:
                self.phase = "write"
                self.offset = int.from_bytes(payload[17:21], "big") * 512
                self.count = int.from_bytes(payload[22:24], "big") * 512
                if (not self.flushes or payload[12] or count != self.count or not 0 < count <= self.batch_size
                        or self.offset + count > len(self.image)):
                    raise RuntimeError("Bad WRITE(10)")
            return 0, b""
        failing = self.phase == "status" and self.fault is not None
        response = super().bulk(ep, length, payload)
        self.injected |= failing
        return response


def exercise_failure(folder, iso, kvm, failure, ehci=False):
    folder.mkdir()
    log = folder / "desktop.log"
    # Lose the status of a full batch before the final short write.
    content = b"0123456789abcdef\r\n" * 1900 if failure == "batch" else b"before"
    path = fixture(folder, "failure", content)
    image = bytearray(path.read_bytes())
    command = guest(iso, log, kvm, desktop=True) + [
        "-device", "usb-ehci,id=hc" if ehci else "qemu-xhci,id=hc",
        "-device", "usb-kbd,bus=hc.0,port=1",
        "-device", "usb-mouse,bus=hc.0,port=3",
        "-chardev", "socket,id=redir,path=storage.sock",
        "-device", "usb-redir,chardev=redir,bus=hc.0,port=2",
    ]
    with socket.socket(socket.AF_UNIX) as listener:
        listener.bind(str(folder / "storage.sock"))
        listener.listen(1)
        listener.settimeout(10)
        with subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
            try:
                with listener.accept()[0] as stream:
                    stream.settimeout(5)
                    disk = WritePeer(stream, image, failure, 16384 if ehci else 32768)

                    def serve(seconds, marker=None):
                        deadline = time.monotonic() + seconds
                        while time.monotonic() < deadline:
                            if select.select([stream], [], [], 0.04)[0]:
                                disk.service()
                            elif marker and log.exists() and marker in log.read_text(errors="replace"):
                                return
                        if marker:
                            raise RuntimeError(f"Missing {marker} in {log}")

                    def key(code, pause=0.16):
                        vm.stdin.write(f"sendkey {code} 70\n".encode())
                        vm.stdin.flush()
                        serve(pause)

                    serve(2.5)
                    key("w")
                    serve(120, "compositor present pid=")
                    serve(1)
                    if failure == "probe":
                        text = log.read_text(errors="replace")
                        if (not disk.injected or disk.flushes != 1 or disk.writes or image != path.read_bytes()
                                or "disk D: format=Fat32 sectors=131072 mounted=true writable=false" not in text
                                or "USB storage removed" in text or "panic" in text):
                            raise RuntimeError("Expected read-only fallback after refused cache probe")
                        print("USB FAT32 cache probe refused: mounted read-only without writes", flush=True)
                        return
                    if failure == "eject":
                        def send(command, pause=0.16):
                            vm.stdin.write((command + "\n").encode())
                            vm.stdin.flush()
                            serve(pause)

                        select_drive(send)
                        click(send)
                        send("screendump failed-eject.ppm", 0.4)
                        serve(5, "USB eject letter=68 status=1117")
                        text = log.read_text(errors="replace")
                        if (not disk.injected or disk.writes or disk.flushes != 2 or "panic" in text
                                or "USB storage removed" not in text or "USB eject letter=68 status=0" in text):
                            raise RuntimeError("Bad flush failure handling during eject")
                        print("USB eject: failed flush reported and device withdrawn", flush=True)
                        return
                    key("meta_l-r", 1.2)
                    keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot", " ": "spc"}
                    for c in r"notepad.exe d:\note.txt":
                        key(keys.get(c, c))
                    key("ret", 1.5)
                    key("ctrl-home")
                    key("a")
                    key("ctrl-s")
                    serve(12, "USB storage removed")
                    serve(0.6)
                    text = log.read_text(errors="replace")
                    operation = "write" if failure == "batch" else failure
                    if (not disk.injected or not disk.writes or f"USB {operation} failed" not in text
                            or "panic" in text or "USB hotplug stopped" in text):
                        raise RuntimeError(f"Failed to contain {failure} error")
                    print(f"USB FAT32 {failure} failure: drive withdrawn without replay", flush=True)
            finally:
                vm.terminate()
                try:
                    vm.wait(5)
                except subprocess.TimeoutExpired:
                    vm.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    parser.add_argument("--kvm", action="store_true")
    parser.add_argument("--ehci", action="store_true", help="use USB 2.0 for whole-disk, fault and partition checks")
    parser.add_argument("--work-dir", type=Path, help="directory for disposable images and logs")
    parser.add_argument("--faults", action="store_true", help="inject write and flush failures via usb-redir")
    parser.add_argument("--partitions", action="store_true", help="test ejection and partition writes with sfdisk")
    parser.add_argument("--tray", action="store_true", help="check the USB tray icon and click through to Eject")
    parser.add_argument("--tree", action="store_true", help="test writable nested FAT32 directories")
    parser.add_argument("--explorer-progress", action="store_true", help="complete and cancel Explorer copies")
    parser.add_argument("--copy-progress", type=Path, help="path to the x64 copy_progress.rs probe")
    parser.add_argument("--list-selection", type=Path, help="path to the x64 list_selection.rs probe")
    parser.add_argument("--explorer-batch", action="store_true", help="check Explorer folder copies and selections")
    parser.add_argument("--explorer-scroll", action="store_true", help="check read-only Explorer navigation")
    parser.add_argument("--space", type=Path, help="run the USB space API probe")
    parser.add_argument("--attributes", action="store_true", help="check FAT32 space and Explorer attribute changes")
    parser.add_argument("--drag", action="store_true", help="check Explorer file drag and drop")
    parser.add_argument("--sort", action="store_true", help="check Explorer sorting and hidden items")
    parser.add_argument("--properties", action="store_true", help="check Explorer selection properties")
    parser.add_argument("--recycle", action="store_true", help="check Explorer recycling across boots")
    parser.add_argument("--explorer", action="store_true", help="exercise Explorer file commands")
    parser.add_argument("--unicode", type=Path, help="path to the x64 or x86 usb_unicode.rs probe")
    parser.add_argument("--move", type=Path, help="path to the x64 usb_move.rs probe")
    parser.add_argument("--large", type=Path, help="path to the x64 usb_large.rs probe")
    parser.add_argument("--capacity", type=int, choices=[16, 32, 64, 128], help="sparse FAT32 size in GiB")
    parser.add_argument("--throughput", type=Path, help="path to the x64 usb_throughput.rs probe")
    args = parser.parse_args()
    if args.ehci and any(v for k, v in vars(args).items()
                         if k not in ("iso", "kvm", "ehci", "faults", "partitions", "tray", "work_dir")):
        parser.error("--ehci supports the default, --faults, --tray and --partitions checks")
    folder = Path(tempfile.mkdtemp(prefix="usb-write-", dir=args.work_dir or ROOT / "target")).resolve()
    print(folder, flush=True)
    if args.tray:
        exercise_tray(folder / "tray", args.iso.resolve(), args.kvm, args.ehci)
        return
    if args.throughput:
        exercise_throughput(folder / "throughput", args.iso.resolve(), args.kvm, args.throughput.resolve())
        return
    if args.capacity:
        exercise_capacity(folder / "capacity", args.iso.resolve(), args.kvm, args.capacity)
        return
    if args.explorer_progress:
        for mode in ("escape", "button", "close", "finish"):
            exercise_explorer_progress(folder / mode, args.iso.resolve(), args.kvm, mode)
        return
    if args.copy_progress:
        exercise_copy_progress(folder / "progress", args.iso.resolve(), args.kvm, args.copy_progress.resolve())
        return
    if args.list_selection:
        exercise_list_selection(folder / "list", args.iso.resolve(), args.kvm, args.list_selection.resolve())
        return
    if args.explorer_batch:
        exercise_explorer_batch(folder / "batch", args.iso.resolve(), args.kvm)
        exercise_explorer_full(folder / "full", args.iso.resolve(), args.kvm)
        return
    if args.explorer_scroll:
        exercise_explorer_scroll(folder / "scroll", args.iso.resolve(), args.kvm)
        return
    if args.space:
        exercise_space(folder / "space", args.iso.resolve(), args.kvm, args.space.resolve())
        return
    if args.attributes:
        exercise_attributes(folder / "attrs", args.iso.resolve(), args.kvm)
        return
    if args.drag:
        exercise_drag(folder / "drag", args.iso.resolve(), args.kvm)
        return
    if args.sort:
        exercise_sort(folder / "sort", args.iso.resolve(), args.kvm)
        return
    if args.properties:
        exercise_properties(folder / "props", args.iso.resolve(), args.kvm)
        return
    if args.recycle:
        exercise_recycle(folder / "recycle", args.iso.resolve(), args.kvm)
        return
    if args.explorer:
        exercise_explorer(folder / "explorer", args.iso.resolve(), args.kvm)
        return
    if args.unicode:
        exercise_unicode(folder / "unicode", args.iso.resolve(), args.kvm, args.unicode.resolve())
        return
    if args.move:
        exercise_move(folder / "move", args.iso.resolve(), args.kvm, args.move.resolve())
        return
    if args.large:
        exercise_large(folder / "large", args.iso.resolve(), args.kvm, args.large.resolve())
        return
    if args.tree:
        exercise_tree(folder / "tree", args.iso.resolve(), args.kvm)
        exercise_tree(folder / "growth", args.iso.resolve(), args.kvm, growth=True)
        return
    if args.partitions:
        for scheme in ("dos", "gpt"):
            exercise_partitions(folder / scheme, args.iso.resolve(), args.kvm, scheme, ehci=args.ehci)
        exercise_partitions(folder / "default", args.iso.resolve(), args.kvm, "dos", False, args.ehci)
        return
    exercise(folder / "opt-in", args.iso.resolve(), args.kvm, True, args.ehci)
    exercise(folder / "default", args.iso.resolve(), args.kvm, False, args.ehci)
    if args.faults:
        for failure in ("probe", "write", "batch", "flush", "eject"):
            exercise_failure(folder / failure, args.iso.resolve(), args.kvm, failure, args.ehci)


if __name__ == "__main__":
    main()
