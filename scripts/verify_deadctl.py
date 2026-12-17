"""Exercise the development service on a disposable Sandy Bridge QEMU guest."""
import argparse
import io
import threading
import time
import deadctl
import hashlib
import json
from pathlib import Path
import os
import secrets
import shutil
import socket
import struct
import subprocess
import sys
import tempfile

import lab_media
from lab_workspace import Workspace, git
from lab_link import Link, GuestError, MAX, LIMIT, png
from dev_bridge import context, ROOT
from verify_devlink import guest, request, build, EXE, OUT


def require(ok, what):
    if not ok:
        raise RuntimeError(what)


def denied(code, command, *args):
    try:
        command(*args)
    except GuestError as e:
        if e.code == code:
            return
        raise
    raise RuntimeError(f"Expected failure {code}")


def transfers(link):
    require(link.request(b"V") == b"DeadOS amd64 DL1", "Protocol probe")
    for path in (b"src/../LAB.PSK", b"src/NUL.txt", b"src/c:file", b"src//foo",
                 b"src/a.", b"src/a\\b", b"src/COM1", b"src/test~1"):
        denied(87, link.request, b"H", path)
    denied(5, link.request, b"G", b"LAB.SEED")
    denied(5, link.put, "out/file", b"")
    denied(223, link.request, b"P", struct.pack("<I", LIMIT+1) + bytes(32) + b"src/big")
    denied(87, link.request, b"J", b"other")
    print("Verified path, size and job restrictions", flush=True)
    name = "src/sub/round trip.bin"
    for n in (0, MAX, MAX+1, 65539):
        data = bytes(i % 256 for i in range(n))
        link.put(name, data)
        require(link.get(name) == data, "Binary mismatch")
        require(link.digest(name) == hashlib.sha256(data).digest(), "Hash mismatch")
        print("Verified binary length", n, flush=True)
    link.send(b"P", struct.pack("<I", 3) + bytes(32) + name.encode())
    link.read(b"R")
    link.send(b"D", b"bad")
    denied(23, link.read)
    denied(23, link.request, b"X", bytes(32) + name.encode())
    require(link.get(name) == data, "Failed update lost old file")
    print("Corruption rejected and original preserved", flush=True)


def lookup_checks():
    end = b"Discovery complete. Driver unloaded.\n"
    survey = (b"2.4 GHz  Test_EXT\n5 GHz    test\nDual     Test \n"
              b"2.4 GHz  \\xC3\\xA9\\x5C\n" + end)
    for name in ("Test_EXT", "test", "Test ", "\u00e9\\"):
        require(deadctl.legacy_find(deadctl.ssid_bytes(name), survey)[0] == 0, "Missed exact match")
    for name in (b"Test", b"Tes", b"TEST", b"\\xC3\\xA9\\x5C"):
        require(deadctl.legacy_find(name, survey)[0] == 3, "Unexpected partial match")
    omitted = b"Additional names omitted by the radio inventory.\n"
    require(deadctl.legacy_find(b"Test", omitted + survey)[0] == 2, "Unreported truncation")
    require(deadctl.legacy_find(b"Test", b"2.4 GHz  Test\n")[0] == 1, "Accepted partial output")
    for name in ("", "\0", "a" * 33, "\u00e9" * 17):
        try:
            deadctl.ssid_bytes(name)
        except ValueError:
            continue
        raise RuntimeError("Invalid name accepted")


def display_checks():
    class Samples:
        def __init__(self, change=None):
            self.choices = []
            self.change = change

        def request(self, op, payload):
            require(op == b"B" and len(payload) == 1, "Expected one copy selector")
            index = len(self.choices)
            choice = payload[0]
            self.choices.append(choice)
            # Deliberately slow warm-ups. Cover a mixed and a complete copy.
            cpu = 100000 if index % 10 < 2 else 1000 + (index % 10) * 100
            size = (640, 400, 400, 5) if choice & 2 else (1366, 768, 384, 16)
            values = [1000000, cpu, cpu // 2, 1366, 768, *size]
            if index == 11 and self.change:
                self.change(values)
            return struct.pack("<QQQ6I", *values)

    link = Samples()
    record = deadctl.compare_display_copies(link, lambda: False)
    require(link.choices == [0, 1] * 5 + [2, 3] * 5, "Unbalanced order")
    for item in record["workloads"]:
        require(len(item["samples"]) == 8 and item["cpu_median_ms"] == 1.55
                and item["accelerated_median_ms"] == .775, "Incorrect copy medians")
    require(record["workloads"][0]["gpu_rows"] == 384, "Missing CPU remainder")
    with tempfile.TemporaryDirectory() as tmp:
        link = Samples()
        link.screen_enabled = True
        session = deadctl.Session(link, Path(tmp))
        output = bytearray()
        require(session.execute(["diag", "gpu"], output.extend, lambda: False) == 0,
                "Mock display comparison failed")
        require(b"GPU + CPU" in output and b"400 GPU rows" in output,
                "Missing coverage in display summary")
        require((session.directory / "0001.json").read_bytes() == deadctl.encoded(record),
                "Missing raw paired samples")
    for field, value in [(0, 1), (2, 0), (3, 1024), (7, 300), (8, 17)]:
        try:
            deadctl.compare_display_copies(Samples(lambda v: v.__setitem__(field, value)), lambda: False)
        except ValueError:
            continue
        raise RuntimeError("Accepted inconsistent display sample")
    stopped = Samples()
    try:
        deadctl.compare_display_copies(stopped, lambda: len(stopped.choices) == 2)
    except ValueError:
        require(len(stopped.choices) == 2, "Unexpected replay after cancellation")
    else:
        raise RuntimeError("Ignored display cancellation")


def render_checks():
    class Scenes:
        screen_enabled = True

        def __init__(self, fault=None):
            self.count = 0
            self.fault = fault

        def request(self, op, arg):
            scene = self.count % 3
            require(op == b"R" and arg == bytes([scene]), "Unexpected render choice")
            self.count += 1
            frame = bytearray(struct.pack("<QQII", 1000000, self.count * 100, self.count, scene))
            for y in range(32):
                for x in range(32):
                    near = x >= 2 and y >= 3 and (x-1.5)/24 + (y-2.5)/20 < 1
                    far = x >= 8 and y >= 9 and (x-7.5)/20 + (y-8.5)/16 < 1
                    frame.extend(b"\xff\0\0" if near and (scene != 2 or not far)
                                 else b"\0\xff\0" if far else b"\x11\x22\x33")
            if self.count == 4 and self.fault:
                self.fault(frame)
            return bytes(frame)

    with tempfile.TemporaryDirectory() as tmp:
        mock = Scenes()
        session = deadctl.Session(mock, Path(tmp))
        output = bytearray()
        require(session.execute(["diag", "gpu3d"], output.extend, lambda: False) == 0,
                "Mock 3D test failed")
        require(mock.count == 12 and b"0.800 ms" in output, "Unexpected 3D timing")
        images = [p.read_bytes() for p in session.directory.glob("0001.*.png")]
        require(len(images) == 3 and len(set(images)) == 2, "Incorrect render images")
        mock.screen_enabled = False
        require(session.execute(["diag", "gpu3d"], output.extend, lambda: False) == 1
                and mock.count == 12, "Submitted without screen consent")
    class Interleaved(Scenes):
        def request(self, op, arg):
            frame = bytearray(super().request(op, arg))
            struct.pack_into("<I", frame, 16, self.count * 2)
            return bytes(frame)

    record, _ = deadctl.render_scenes(Interleaved(), lambda: False)
    require([s["sequence"] for s in record["samples"]] == list(range(2, 25, 2)),
            "Lost render sequence across local window draws")
    for fault in (lambda f: f.pop(), lambda f: f.__setitem__(16, 3),
                  lambda f: f.__setitem__(16, 1), lambda f: f.__setitem__(16, 0),
                  lambda f: struct.pack_into("<I", f, 16, 1 << 28),
                  lambda f: f.__setitem__(20, 2), lambda f: f.__setitem__(0, 0),
                  lambda f: f.__setitem__(24, 0), None):
        mock = Scenes(fault)
        try:
            deadctl.render_scenes(mock, lambda: fault is None and mock.count == 4)
        except ValueError:
            require(mock.count == 4, "Unexpected draw after failed frame or cancellation")
        else:
            raise RuntimeError("Render test accepted malformed or cancelled request")


def diagnostics(link, work, stream):
    lookup_checks()
    display_checks()
    render_checks()
    for malformed in (b"", bytes([3]), bytes(2)):
        denied(87 if link.screen_enabled else 5, link.request, b"R", malformed)
    for scene in range(3):
        denied(50 if link.screen_enabled else 5, link.request, b"R", bytes([scene]))
    for malformed in (b"", bytes([1]), bytes(16), bytes(18), bytes(337), bytes([4])+bytes(16)):
        denied(87 if link.screen_enabled else 5, link.request, b"T", malformed)
    for count in (1, 20):
        faces = struct.pack("<8H", 277, 45, 377, 107, 461, 198, 0x1b72, 0xae) * count
        denied(50 if link.screen_enabled else 5, link.request, b"T", b"\x01" + faces)
    # No Intel panel on this guest. Check the request boundary and make
    # sure the absent engine cannot produce a successful timing report.
    for malformed in (b"", bytes([4]), bytes(2)):
        denied(87 if link.screen_enabled else 5, link.request, b"B", malformed)
    for choice in range(4):
        denied(50 if link.screen_enabled else 5, link.request, b"B", bytes([choice]))
    print("Verified display benchmark gating", flush=True)
    entries = list(link.logs(0))
    log = b"".join(chunk for _, chunk in entries)
    require(b"deadctl ready" in log, "Missing agent trace")
    end = entries[-1][0] + len(entries[-1][1])
    print("Kernel log bytes", len(log), flush=True)
    output = bytearray()
    code = link.job("net", output.extend, lambda: False)
    print("netdiag", code, bytes(output[:180]), flush=True)
    require(code == 0 and b"DeadOS Ethernet diagnostics" in output and b"DHCP: Bound" in output, "Missing netdiag output")
    # This guest has no Intel WLAN hardware. Every explicit radio job must
    # reach NETDIAG and report that the lab is unavailable.
    denied(87, link.job, "wlan-handshake extra", output.extend, lambda: False)
    for malformed in (b"", bytes(32) + b"Test", bytes(range(32)), bytes(range(32)) + bytes(3),
                      bytes(range(32)) + b"x"*33):
        for op in (b"W", b"A"):
            denied(87, link.request, op, malformed)
    for op in (b"W", b"A"):
        denied(50, link.request, op, bytes(range(32)) + b"Test")
    for op in (b"I", b"U", b"N"):
        denied(87, link.request, op, b"x")
        denied(50, link.request, op, b"")
    for bad in ("", "a", "00", "xx", "12&3", "12"*33):
        for operation in ("wlan-find ", "wlan-station ", "wlan-link ", "wlan-auth ", "wlan-assoc ", "wlan-eapol "):
            denied(87, link.job, operation + bad, output.extend, lambda: False)
    for job in ("wlan-setup", "wlan-listen-2g", "wlan-listen-5g", "wlan-report",
                "wlan-find 54657374", "wlan-find " + "ff"*32, "wlan-station " + "ff"*32, "wlan-link " + "ff"*32, "wlan-auth " + "ff"*32,
                "wlan-assoc " + "ff"*32, "wlan-eapol " + "ff"*32):
        output.clear()
        code = link.job(job, output.extend, lambda: False)
        require(code == 1 and b"Intel 6300 lab unavailable" in output, f"{job} missing adapter")
    print("Verified WLAN diagnostics without hardware", flush=True)
    later = b"".join(chunk for _, chunk in link.logs(end))
    require(b"process exited" in later, "Missing incremental log")
    if not link.screen_enabled:
        denied(5, link.screenshot)
        print("Verified desktop capture denial", flush=True)
        return
    ppm = work / "desktop.ppm"
    request(stream, "screendump", filename=str(ppm))
    width, height, rgb = link.screenshot()
    (OUT / "lab-screen.png").write_bytes(png(width, height, rgb))
    magic, dims, maxval, raw = ppm.read_bytes().split(b"\n", 3)
    require(magic == b"P6" and dims == f"{width} {height}".encode() and maxval == b"255"
            and len(raw) == len(rgb) and len(set(rgb)) > 20, "Malformed desktop")
    ratio = sum(x == y for x, y in zip(rgb, raw)) / len(rgb)
    print("Screenshot", width, height, "QEMU channel agreement", ratio, flush=True)
    require(ratio > .98, "Snapshot differs from visible desktop")


def jobs(link, work):
    workspace = Workspace(link)
    repo = work / "repo"
    subprocess.run(["git", "clone", "-q", "--local", "--shared", "--no-checkout", ROOT, repo], check=True)
    src = repo / "project"
    src.mkdir()
    (src / "example.rs").write_text("#![no_std]\n#![no_main]\ncompile_error!(\"intentional compile error\");")
    (src / "extra.bin").write_bytes(b"old")
    (src / "sub").mkdir()
    (src / "sub/main.rs").write_bytes((ROOT / "scripts/fixtures/rust_hello.rs").read_bytes())
    first = workspace.deploy(repo, ["project"], True)
    require(len(first["sent"]) == 3 and first["manifest"]["revision"] == git(ROOT, "rev-parse", "HEAD").decode().strip(), "Initial workspace")
    require(workspace.deploy(repo, ["project"], True)["skipped"] == 3, "Unchanged workspace")
    (src / "extra.bin").unlink()
    (src / "sub/main.rs").write_bytes((src / "sub/main.rs").read_bytes() + b"\n// changed\n")
    delta = workspace.deploy(repo, ["project"], True)
    require(delta["sent"] == ["project/sub/main.rs"] and delta["removed"] == ["project/extra.bin"]
            and delta["manifest"]["snapshot"] != first["manifest"]["snapshot"]
            and link.digest("src/project/extra.bin") is None
            and link.digest("src/sub/round trip.bin") is not None, "Incremental sync mismatch")
    print("Incremental sync and scoped deletion passed", flush=True)

    def job(name, cancel=False):
        data = bytearray()
        code, manifest = workspace.job(name, data.extend, lambda: cancel)
        print(name, "exit", code, bytes(data[:300]), flush=True)
        if name.startswith(("build ", "test ")):
            require(manifest.get("snapshot"), "Missing source identity")
        return code, data

    code, output = job("rustc")
    require(code == 0 and b"rustc " in output, "Compiler version")
    require(job("build project/sub/main.rs", True)[0] == 1223, "Cancellation")
    code, output = job("build project/example.rs")
    require(code != 0 and b"intentional compile error" in output, "Expected compiler diagnostics")
    require(job("build project/sub/main.rs")[0] == 0 and link.get("out/work.obj")[:2] == b"\x64\x86",
            "Missing AMD64 COFF object")
    deployment = workspace.deploy(ROOT, ["iwl6300"], True)
    print("Deploying receiver", deployment["manifest"]["snapshot"], flush=True)
    require(job("build iwl6300")[0] == 0, "Receiver build")
    try:
        job("scan iwl6300")
    except ValueError as error:
        require("Test the current receiver" in str(error), "Unexpected scan preflight")
    else:
        raise RuntimeError("Untested driver ran")
    code, output = job("test iwl6300")
    require(code == 0 and b"receiver passed and unloaded" in output, "Receiver test")
    code, output = job("scan iwl6300")
    require(code == 50 and b"result=00000032" in output, "Worker without radio")
    print("Synced receiver built, tested and unloaded", flush=True)


def control_tests(link, work, full, gen6=False):
    # Exercise exactly the loopback protocol used by separate deadctl invocations.
    with socket.create_server(("127.0.0.1", 0)) as local:
        address = local.getsockname()
    key = secrets.token_bytes(32)
    session = deadctl.Session(link)
    failures = []

    def serve():
        try:
            deadctl.control(session, key, address)
        except Exception as e:
            failures.append(e)

    def cli(*args, expected=0):
        out = io.BytesIO()
        for attempt in range(30):
            try:
                status = deadctl.client(key, list(args), address, out)
                break
            except ConnectionRefusedError:
                if attempt == 29:
                    raise
                time.sleep(.1)
        require(status == expected, f"deadctl {args} status {status}, output {out.getvalue()[:300]}")
        return out.getvalue()

    server = threading.Thread(target=serve, daemon=True)
    server.start()
    require(b"DeadOS amd64" in cli("status"), "Status command")
    sample = work / "binary.dat"
    sample.write_bytes(secrets.token_bytes(262155))
    cli("put", str(sample))
    cli("pull", "exchange/binary.dat")
    require((session.directory / "binary.dat").read_bytes() == sample.read_bytes(), "CLI roundtrip")
    cli("pull", "exchange/binary.dat", expected=1)
    cli("diag", "net")
    reason = b"unavailable" if link.screen_enabled else b"serve-screen"
    require(reason in cli("diag", "gpu", expected=1), "Unexpected GPU comparison result")
    require(reason in cli("diag", "gpu3d", expected=1), "Unexpected GPU render result")
    require(reason in cli("diag", "gpu-tile", expected=1), "Unexpected GPU tile result")
    require(b"Synthetic WPA2 handshake passed. Intel framing and CCMP passed." in cli("diag", "wlan-handshake"),
            "Missing supplicant known-answer check")
    # Exercise both paired channels using only the public IEEE example.
    # This operation must never become a command log or a job receipt.
    before = set(session.directory.iterdir())
    for retain in (False, True):
        test = deadctl.wpa2_request("IEEE", "password", retain)
        out = io.BytesIO()
        status = deadctl.request_local(key, test, address, out)
        require(status == 1 and out.getvalue() == b"Intel 6300 lab unavailable\n",
                "WPA2 action did not report the absent device")
    for cmd in ("wifi-status", "wifi-dhcp", "disconnect"):
        require(b"Intel 6300 lab unavailable" in cli(cmd, "iwl6300", expected=1),
                f"{cmd} did not report the absent device")
    require(before == set(session.directory.iterdir()), "Unexpected WLAN receipt")
    require(test[-1].encode() not in session.kernel.read_bytes(), "Unexpected key in kernel log")
    print("Verified bounded WPA2 operation without a job receipt", flush=True)
    require(b"Intel 6300 lab unavailable" in cli("find", "iwl6300", "Guest & Test", expected=1),
            "Exact-name lookup did not reach the guest")
    require(b"Intel 6300 lab unavailable" in cli("station", "iwl6300", "Guest & Test", expected=1),
            "Station test did not reach the guest")
    require(b"Intel 6300 lab unavailable" in cli("link", "iwl6300", "Guest & Test", expected=1),
            "Link test did not reach the guest")
    require(b"Intel 6300 lab unavailable" in cli("auth", "iwl6300", "Guest & Test", expected=1),
            "Authentication test did not reach the guest")
    require(b"Intel 6300 lab unavailable" in cli("assoc", "iwl6300", "Guest & Test", expected=1),
            "Association test did not reach the guest")
    require(b"Intel 6300 lab unavailable" in cli("eapol", "iwl6300", "Guest & Test", expected=1),
            "First key test did not reach the guest")
    cli("screenshot", expected=0 if link.screen_enabled else 1)
    if gen6:
        require(reason in cli("diag", "gpu-compare", expected=1), "Gen6 benchmark must reject standard VGA")
        require(b"DeadOS amd64" in cli("status"), "Agent lost after GPU comparison")
        require(b"mask 4181f" in cli("deploy", "gen6"), "Gen6 build and visibility pass")
        require(b"8 of 20" in cli("test", "gen6"), "Gen6 DLL reload")
        turn = cli("test", "gen6-turn")
        require(b"512 tiles against SoftGL" in turn and b"2672 of 10240" in turn, "Gen6 full rotation")
        receipt = session.directory / f"{session.sequence:04d}.json"
        masks = json.loads(receipt.read_bytes())["plan"]["masks"]
        require(len(masks) == 512 and masks[9] == 0x4181f, "Wrong overlap mask in rotation")
        result = cli("diag", "gpu-turn", expected=1)
        if link.screen_enabled:
            require(b"GPU unavailable at pose 0 tile 0" in result, "Unexpected GPU rotation result")
            stem = session.directory / f"{session.sequence:04d}"
            replay = deadctl.load_tile(stem.with_suffix(".tile.json"))
            require(replay["tile"] == 0 and len(replay["faces"]) == masks[0].bit_count()
                    and stem.with_suffix(".failed.json").is_file()
                    and not stem.with_suffix(".png").exists(), "Wrong failed draw artifacts")
        else:
            require(reason in result, "GPU rotation needs serve-screen")
        require(reason in cli("diag", "gpu-compact", expected=1), "Unexpected compact tile result")
        require(b"4096 bytes" in cli("test", "gen6", str(sample), expected=1), "Oversize tile accepted")
        print("Verified Gen6 build, unload, reload and GPU gating", flush=True)
    if full:
        cli("sync", "iwl6300")
        cli("test", "iwl6300", expected=1)
        length = session.kernel.stat().st_size
        require(b"receiver passed and unloaded" in cli("deploy", "iwl6300"), "Deployment")
        require(session.kernel.stat().st_size > length, "Log did not advance")
    require(b"process exited" in cli("logs"), "Missing kernel log")
    cli("stop")
    server.join(5)
    require(not failures and not server.is_alive(), f"Local bridge failure {failures}")
    print("Verified deadctl session", session.directory, flush=True)


def run(args, work, listener):
    tree = work / "tree"
    if args.full and not args.iso:
        shutil.copytree(ROOT / "target/rust-compile/tree", tree)
        shutil.copyfile(ROOT / "target/rust-driver/tree/rt.exe", tree / "reload.exe")
    else:
        tree.mkdir()
    shutil.copyfile(EXE, tree / "dc.exe")
    key = secrets.token_bytes(32)
    listener.bind(("127.0.0.1", 0))
    listener.listen(1)
    listener.settimeout(20)
    lab_media.private_file(work / "LAB.PSK", struct.pack(">H", listener.getsockname()[1])
                           + socket.inet_aton("10.0.2.2") + key)

    def verify(work, stream):
        conn, _ = listener.accept()
        with conn:
            conn.settimeout(100)
            conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            with context(key).wrap_socket(conn, server_side=True) as tls:
                link = Link(tls)
                require(link.screen_enabled == verify.screen, "Capture consent mismatch")
                transfers(link)
                diagnostics(link, work, stream)
                if args.abort:
                    link.send(b"P", struct.pack("<I", 20000) + bytes(32) + b"src/sub/round trip.bin")
                    link.read(b"R")
                    link.send(b"D", b"interrupted")
                    return
                if args.full:
                    jobs(link, work)
                control_tests(link, work, args.full, args.gen6)
                tls.unwrap().close()

    verify.screen = not args.no_screen
    verify.work_agent = args.gen6
    verify.abort = args.abort
    verify.usb = args.usb
    verify.read_only = args.read_only
    verify.second = args.second
    iso = None
    if args.iso:
        iso = work / "boot.iso"
        shutil.copyfile(args.iso, iso)
    guest(work, tree, [], False, legacy=True, lab=verify, built_iso=iso)
    if args.abort:
        data = subprocess.check_output(["mtype", "-i", work / "lab.raw",
                                        "::DLAB/src/sub/round trip.bin"])
        require(data == bytes(i % 256 for i in range(65539)), "Torn file after disconnect")
        print("Interrupted transfer preserved original file on disk")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true")
    parser.add_argument("--gen6", action="store_true",
                        help="Run the newest agent from the scratch drive and compile the Gen6 DLL")
    parser.add_argument("--iso", type=Path)
    parser.add_argument("--abort", action="store_true")
    parser.add_argument("--usb", action="store_true")
    parser.add_argument("--no-screen", action="store_true")
    parser.add_argument("--read-only", action="store_true")
    parser.add_argument("--second", action="store_true")
    args = parser.parse_args()
    if args.gen6 and (not args.iso or args.usb or args.abort):
        parser.error("--gen6 requires --iso with the normal writable scratch volume")
    if (args.read_only or args.second) and not args.usb:
        parser.error("--read-only and --second require --usb")
    if args.read_only and (args.abort or args.second or args.full):
        parser.error("Use --usb --read-only independently")
    if args.iso and not args.iso.is_file():
        parser.error("Select an existing development ISO")
    if os.name == "nt":
        if args.iso and args.iso.is_absolute():
            parser.error("Pass a checkout-relative ISO path")
        build()
        if args.gen6:
            deadctl.build_compare(ROOT)
        if args.full:
            for profile in ("--compile", "--driver"):
                subprocess.run([sys.executable, "-B", "scripts/verify_rust_host.py", profile,
                                "--prepare"], check=True)
        options = [opt for opt in ("--usb", "--second", "--read-only", "--full", "--abort", "--no-screen", "--gen6")
                   if getattr(args, opt[2:].replace("-", "_"))]
        if args.iso:
            options.extend(["--iso", args.iso.as_posix()])
        subprocess.run(["wsl", "-d", "Debian", "--", "python3", "-Bu",
                        "scripts/verify_deadctl.py", *options], check=True)
    else:
        with tempfile.TemporaryDirectory(prefix="deadctl-") as directory, socket.socket() as listener:
            run(args, Path(directory), listener)
