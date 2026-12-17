"""Test one-use TLS pairing against Python 3.13+ OpenSSL, then boot the same PE."""
from pathlib import Path
import contextlib
import os
import re
import secrets
import shutil
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import time

from dev_bridge import context, handle, Codex
from storage_image import create
from verify_compositor import request
import verify_rust_host as rust_host
import lab_media

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target/devlink"
EXE = OUT / "dc.exe"


def build_turn():
    OUT.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        lib = Path(directory) / "libdeados_softgl.rlib"
        exe = Path(directory) / "gen6-turn.exe"
        common = ["rustc", "--edition=2024", "-O"]
        subprocess.run([*common, "--crate-name=deados_softgl", "--crate-type=rlib",
                        "user/softgl/src/lib.rs", "-o", lib], check=True, cwd=ROOT)
        subprocess.run([*common, "--extern", f"deados_softgl={lib}",
                        "scripts/fixtures/gen6_turn.rs", "-o", exe], check=True, cwd=ROOT)
        data = subprocess.check_output([exe], cwd=ROOT)
        if len(data) != 8 + 128 * (320 + 4 * 3072) or not data.startswith(b"GEN6TRN1"):
            raise RuntimeError("Invalid Gen6 turn fixture")
        temp = Path(directory) / "turn.bin"
        temp.write_bytes(data)
        temp.replace(OUT / "turn.bin")


def build():
    OUT.mkdir(exist_ok=True, parents=True)
    lib = OUT / "libdeados_protection.rlib"
    abi = OUT / "libdeados_abi.rlib"
    common = ["rustc", "--edition=2024", "-Cpanic=abort", "-O", "-Ccodegen-units=1"]
    subprocess.run([*common, "--crate-name=deados_abi", "--crate-type=rlib",
                    "crates/abi/src/lib.rs", "-o", abi], check=True)
    subprocess.run([*common, "--crate-name=deados_protection", "--crate-type=rlib",
                    "crates/protection/src/lib.rs", "-o", lib], check=True)
    root = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    linker = root / "lib/rustlib/x86_64-pc-windows-msvc/bin/rust-lld.exe"
    subprocess.run([*common, "-Clto=fat", f"-Clinker={linker}", "--extern", f"deados_protection={lib}",
                    "--extern", f"deados_abi={abi}",
                    "-Clink-arg=/entry:start", "-Clink-arg=/nodefaultlib",
                    "-Clink-arg=/subsystem:console", "--cfg", "devlink_probe", "scripts/fixtures/rust_host.rs", "-o", EXE], check=True)
    build_turn()


@contextlib.contextmanager
def peer(directory, guest, server, mismatch=False, source=None, inbox=None, exchanges=1,
         allow_ask=False, rejected=False):
    key = secrets.token_bytes(32)
    ctx = context(key)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen(1)
        listener.settimeout(.25)
        port = listener.getsockname()[1]
        address = socket.inet_aton("10.0.2.2" if guest else "127.0.0.1")
        (directory / "link.bin").write_bytes(port.to_bytes(2, "big") + address +
                                           (secrets.token_bytes(32) if mismatch else key))
        (directory / EXE.name).write_bytes(EXE.read_bytes())
        finished = threading.Event()
        results = []

        def serve():
            try:
                while not finished.is_set():
                    try:
                        conn, _ = listener.accept()
                    except TimeoutError:
                        continue
                    with conn:
                        conn.settimeout(30)
                        with ctx.wrap_socket(conn, server_side=True, suppress_ragged_eofs=False) as tls:
                            status = handle(tls, server, source=source, inbox=inbox, allow_ask=allow_ask)
                            if status != int(rejected):
                                raise RuntimeError("Unexpected host request status")
                            results.append("ok")
                    if len(results) >= exchanges:
                        break
            except Exception as error:
                results.append(error)

        worker = threading.Thread(target=serve, daemon=True)
        worker.start()
        try:
            yield results
        finally:
            finished.set()
            worker.join(3)
        if mismatch:
            if len(results) != 1 or not isinstance(results[0], ssl.SSLError):
                raise RuntimeError(f"Expected authentication rejection, got {results}")
        elif results != ["ok"] * exchanges:
            raise RuntimeError(f"TLS exchange failed {results}")


def guest(work, tree, results, full, *, built_iso=None, dns=False, legacy=False, lab=None):
    if built_iso is None:
        iso = work / "test.iso"
        subprocess.run([sys.executable, "-B", "scripts/image.py", ROOT,
                        "--output", iso, "--fixture-tree", tree, *(["--dev-lab"] if legacy else [])], check=True)
    else:
        iso = built_iso
    disk = create(work / "data.raw")
    serial = work / "serial.log"
    qmp = work / "qmp"
    args = ["qemu-system-x86_64", "-machine", "pc", "-cpu", "SandyBridge,-aes,-rdrand" if legacy else "max", "-smp", "2",
            "-m", "2048M" if lab else "768M", "-vga", "std", "-boot", "order=d", "-cdrom", iso,
            "-drive", f"file={disk},format=raw,if=ide,index=0",
            "-nic", "user,model=rtl8139", "-display", "none", "-serial", f"file:{serial}",
            "-qmp", f"unix:{qmp},server=on,wait=off", "-monitor", "none", "-no-reboot"]
    usb = lab and lab.usb
    work_agent = lab and getattr(lab, "work_agent", False)
    if legacy:
        if usb:
            # No writable system disk, like the laptop booted from Ventoy.
            at = args.index("-drive")
            del args[at:at+2]
        args.extend(lab_media.scratch(work, usb))
        if work_agent:
            # Exercise an updated agent against an unchanged development ISO.
            subprocess.run(["mcopy", "-i", work / "lab.raw", tree / "dc.exe", "::GPU.EXE"], check=True)
        if usb and lab.read_only:
            import hashlib
            before = hashlib.sha256((work / "stick.raw").read_bytes()).digest()
        if usb and lab.second:
            other = work / "first.raw"
            with other.open("xb") as file:
                file.truncate(64 * 1024 * 1024)
            subprocess.run(["mkfs.fat", "-F", "32", "-s", "1", other], check=True)
            args.extend(["-drive", f"file={other},format=raw,if=none,id=first",
                         "-device", "virtio-blk-pci,drive=first,disable-modern=on"])
    with subprocess.Popen(args) as vm, socket.socket(socket.AF_UNIX) as sock:
        try:
            sock.settimeout(20)
            for _ in range(120):
                try:
                    sock.connect(str(qmp))
                    break
                except (FileNotFoundError, ConnectionRefusedError):
                    time.sleep(.1)
            else:
                raise RuntimeError("QMP unavailable")
            with sock.makefile("rwb", buffering=0) as stream:
                stream.readline()
                request(stream, "qmp_capabilities")

                def wait(pattern, start=0):
                    deadline = time.monotonic() + (360 if lab else 180)
                    while vm.poll() is None and time.monotonic() < deadline:
                        log = serial.read_text(errors="replace") if serial.exists() else ""
                        match = re.search(pattern, log[start:])
                        if match:
                            print(match.group(), flush=True)
                            return match
                        time.sleep(.25)
                    raise RuntimeError(f"Missing {pattern}")

                def key(name):
                    request(stream, "human-monitor-command", **{"command-line": "sendkey " + name + " 75"})
                    time.sleep(.25)

                if usb:
                    deadline = time.monotonic() + 300
                    shot = work / "menu.ppm"
                    while vm.poll() is None and time.monotonic() < deadline:
                        request(stream, "screendump", filename=str(shot))
                        pixels = shot.read_bytes().split(b"\n", 3)
                        start = ((384 - 144 + 48 + 3) * 1024 + 260) * 3
                        if pixels[1] == b"1024 768" and pixels[3][start:start+3] == b"\x21\x62\xae":
                            key("ret" if lab.read_only else "w")
                            break
                        if serial.exists() and serial.stat().st_size > 0:
                            raise RuntimeError("Missed the lab boot menu")
                        time.sleep(.25)
                    if lab.read_only:
                        wait("disk D: format=Fat32 sectors=262144 mounted=true writable=false")
                        wait("lab seed advanced=false")
                        wait("compositor present pid=")
                        request(stream, "quit")
                        vm.wait(8)
                        if before != hashlib.sha256((work / "stick.raw").read_bytes()).digest():
                            raise RuntimeError("Read-only EHCI image changed")
                        print("Verified unchanged read-only USB image and disabled seed")
                        return
                    wait("EHCI FAT32 write probe enabled=true")
                wait("compositor present pid=")
                if legacy:
                    wait("lab seed advanced=true")
                wait("DHCP bound address=")
                time.sleep(2)
                commands = ["status", "fetch", "build", "log"] if full else ["status"]
                if built_iso is not None:
                    commands = ["dns"]
                elif dns:
                    commands.append("dns")
                if lab:
                    commands = ["serve-screen" if lab.screen else "serve"]
                for command in commands:
                    start = len(serial.read_text(errors="replace"))
                    key("meta_l-r")
                    wait("desktop PE role=1", start)
                    time.sleep(1.7)
                    keys = "spc ctrl-a c shift-semicolon backslash d c dot e x e spc".split()
                    if work_agent:
                        keys = "spc ctrl-a d shift-semicolon backslash g p u dot e x e spc".split()
                    suffix = ["spc", "e"] if lab and lab.second else []
                    for name in [*keys, *command, *suffix, "ret"]:
                        key("minus" if name == "-" else name)
                    pid = wait(r'debug A pid=(\d+) "devlink (?:connecting|local build|DNS lookup)"', start).group(1)
                    if lab:
                        wait("devlink TCP connected", start)
                        lab(work, stream)
                    result = wait(rf"desktop process exited pid={pid} status=\S+ mappings_retired=\w+", start)
                    if lab and lab.abort:
                        if not re.search(r"status=(20121|0x0*4e99) mappings_retired=true", result.group()):
                            raise RuntimeError("Disconnect did not propagate the link error")
                        break
                    if "status=0 mappings_retired=true" not in result.group():
                        raise RuntimeError(f"Guest {command} failed")
                    if lab:
                        wait("deadctl stopped", start)
                        break
                    wait({"build": "devlink compile verified", "dns": "devlink DNS verified"}
                         .get(command, "devlink reply verified"), start)
                    time.sleep(1.5)
                for _ in range(120):
                    if lab or built_iso is not None or len(results) >= (3 if full else 1):
                        break
                    time.sleep(.1)
                request(stream, "quit")
                vm.wait(8)
                if legacy:
                    lab_media.check_seed(work)
        finally:
            if vm.poll() is None:
                vm.kill()
                vm.wait()
            if serial.exists():
                name = "image-dns.log" if built_iso is not None else "serial.log"
                if lab:
                    name = ("lab-readonly.log" if lab.read_only else
                            "lab-abort.log" if lab.abort else "lab.log")
                (OUT / name).write_bytes(serial.read_bytes())


if __name__ == "__main__":
    full = "--full" in sys.argv
    if os.name == "nt":
        build()
        if full:
            subprocess.run([sys.executable, "-B", "scripts/verify_rust_host.py", "--compile", "--prepare"], check=True)
        if "--dns" in sys.argv:
            subprocess.run([EXE, "dns"], check=True, timeout=30)
        with Codex() as server:
            print("Local app-server", server.agent, flush=True)
            for bad in [True, False]:
                with tempfile.TemporaryDirectory() as work, peer(Path(work), False, server, bad):
                    result = subprocess.run([Path(work) / EXE.name], timeout=30)
                    print("Windows", "wrong key" if bad else "paired", result.returncode, flush=True)
                if (result.returncode != 0) != bad:
                    raise RuntimeError("Unexpected Windows exit")
            with tempfile.TemporaryDirectory() as work:
                directory = Path(work)
                with peer(directory, False, server, rejected=True):
                    result = subprocess.run([directory / EXE.name, "fetch"], timeout=30, capture_output=True)
                    if result.returncode != 20104 or (directory / "work.rs").exists():
                        raise RuntimeError("Unconfigured source was accepted")
                print("Verified default source denial")
            for command in ["fetch", "log"]:
                with tempfile.TemporaryDirectory() as work:
                    directory = Path(work)
                    source = ROOT / "scripts/fixtures/rust_hello.rs"
                    with peer(directory, False, server, source=source, inbox=directory):
                        (directory / "build.log").write_bytes(b"sample build log")
                        subprocess.run([directory / EXE.name, command], timeout=30, check=True)
                    if command == "fetch":
                        if (directory / "work.rs").read_bytes() != source.read_bytes():
                            raise RuntimeError("Source content mismatch")
                        (directory / "work.rs").write_bytes(b"existing work")
                        with peer(directory, False, server, source=source):
                            result = subprocess.run([directory / EXE.name, "fetch"], timeout=30, capture_output=True)
                            if result.returncode == 0 or (directory / "work.rs").read_bytes() != b"existing work":
                                raise RuntimeError("Existing source overwritten")
                        print("Verified refusal to overwrite existing source")
                    else:
                        received, = directory.glob("build-*.log")
                        if received.read_bytes() != b"sample build log":
                            raise RuntimeError("Log content mismatch")
        if "--prepare" not in sys.argv:
            subprocess.run(["wsl", "-d", "Debian", "--", "python3", "-B", "scripts/verify_devlink.py", *(["--full"] if full else []), *(["--dns"] if "--dns" in sys.argv else []), *(["--legacy"] if "--legacy" in sys.argv else [])], check=True)
    else:
        with tempfile.TemporaryDirectory(prefix="devlink-") as directory, Codex() as server:
            print("Local app-server", server.agent, flush=True)
            tree = Path(directory) / "tree"
            if full:
                rust_host.TREE = ROOT / "target/rust-compile/tree"
                rust_host.validate_tree("core")
                shutil.copytree(rust_host.TREE, tree)
            else:
                tree.mkdir()
            with peer(tree, True, server, source=ROOT / "scripts/fixtures/rust_hello.rs",
                      inbox=Path(directory), exchanges=3 if full else 1) as results:
                guest(Path(directory), tree, results, full, dns="--dns" in sys.argv, legacy="--legacy" in sys.argv)
            if full:
                log, = Path(directory).glob("build-*.log")
                if log.read_bytes() != b"Compiled work.obj\r\n":
                    raise RuntimeError("Unexpected compiler log")
                print("Guest source, local build and log exchange passed")
