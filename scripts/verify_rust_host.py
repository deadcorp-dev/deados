"""Run the same freestanding child-process probe on Windows and DeadOS."""
from pathlib import Path
import argparse
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time

from verify_compositor import request
from storage_image import create

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target/rust-host"
TREE = OUT / "tree"


def transcript(version, sysroot, compile_probe):
    ok = "result=00000000\n"
    if compile_probe == "driver":
        return ("receiver 1 ready\nincompatible ABI rejected, receiver 1 retained\n"
                f"receiver 2 ready, both images unloaded\n{ok}")
    expected = (f"--pipewin32 native\n{ok}--version{version}\n{ok}"
                f"--print sysroot{sysroot}\n{ok}")
    if compile_probe == "cargo":
        build = f"build --locked --offline --release --quiet{ok}"
        return (f"--pipewin32 native\n{ok}--version{version}\n{ok}{build}"
                f"Hello from Rust\n{ok}{build}")
    if compile_probe:
        options = " -Cprefer-dynamic" if compile_probe == "std" else ""
        libraries = " ruststd.lib" if compile_probe == "std" else ""
        message = "Rust std sum = 136" if compile_probe == "std" else "Hello from Rust"
        expected += (f"--edition=2024 -Cpanic=abort -O{options} --emit=obj hello.rs -o hello.obj{ok}"
                     "-flavor link /entry:start /subsystem:console /nodefaultlib "
                     f"/out:hello.exe hello.obj kernel32.lib{libraries}COFF amd64\n{ok}"
                     f"{message}\n{ok}")
    return expected


def rust_libraries(compile_probe):
    if compile_probe == "std":
        return ("core", "compiler_builtins", "alloc", "cfg_if", "hashbrown", "panic_abort",
                "panic_unwind", "rustc_demangle", "rustc_std_workspace_alloc",
                "rustc_std_workspace_core", "std", "std_detect", "unwind", "windows_link")
    return ("core", "compiler_builtins")


def validate_tree(compile_probe):
    required = ["rt.exe", "rust/bin/rustc.exe", "rust/bin/rustc_driver-*.dll",
                "rust/COPYRIGHT.html", "rust/COPYRIGHT-library.html"]
    if compile_probe:
        required += ["kernel32.lib", "rust/bin/rust-lld.exe"]
        required += (["driver.rs", "rust_driver_abi.rs", "beacon.rs"]
                     if compile_probe == "driver" else ["hello.rs"])
        required += [f"rust/lib/rustlib/x86_64-pc-windows-msvc/lib/lib{prefix}-*.{ext}"
                     for prefix in rust_libraries(compile_probe) for ext in ("rlib", "rmeta")]
    if compile_probe == "std":
        required += ["std-*.dll", "ruststd.lib"]
    if compile_probe == "cargo":
        required += ["Cargo.toml", "Cargo.lock", "rust/bin/cargo.exe", ".cargo/config.toml"]
        required += ["rust/cargo/" + name for name in CARGO_LICENSES]
    inputs = set()
    for pattern in required:
        source, = TREE.glob(pattern)
        if not source.is_file() or source.is_symlink():
            raise ValueError(f"Invalid staged input {source}")
        inputs.add(source)
    extra = {path for path in TREE.rglob("*") if path.is_file() or path.is_symlink()} - inputs
    if extra:
        raise ValueError(f"Unexpected files in development image staging directory: {extra}")


CARGO_LICENSES = ("LICENSE-APACHE", "LICENSE-MIT", "LICENSE-THIRD-PARTY")


def stage_cargo(root, tools):
    shutil.copyfile(root / "bin/cargo.exe", tools / "cargo.exe")
    notices = TREE / "rust/cargo"
    notices.mkdir(exist_ok=True)
    for name in CARGO_LICENSES:
        shutil.copyfile(root / "share/doc/cargo" / name, notices / name)
    (TREE / "Cargo.toml").write_text("""
[workspace]
[package]
name = "hello"
version = "0.1.0"
edition = "2024"
[[bin]]
name = "hello"
path = "hello.rs"
[profile.release]
panic = "abort"
codegen-units = 1
""", encoding="ascii")
    (TREE / "Cargo.lock").write_text("""
version = 4
[[package]]
name = "hello"
version = "0.1.0"
""", encoding="ascii")
    (TREE / ".cargo").mkdir(exist_ok=True)
    (TREE / ".cargo/config.toml").write_text("""
[build]
jobs = 1
rustflags = ["-Clinker=rust/bin/rust-lld.exe", "-Clinker-flavor=lld-link",
             "-Clink-arg=/entry:start", "-Clink-arg=/subsystem:console",
             "-Clink-arg=/nodefaultlib", "-Clink-arg=kernel32.lib"]
""", encoding="ascii")


def prepare(compile_probe):
    root = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    linker = root / "lib/rustlib/x86_64-pc-windows-msvc/bin/rust-lld.exe"
    tools = TREE / "rust/bin"
    tools.mkdir(parents=True, exist_ok=True)
    for name in ("COPYRIGHT.html", "COPYRIGHT-library.html"):
        shutil.copyfile(root / "share/doc/rust" / name, TREE / "rust" / name)
    (driver,) = (root / "bin").glob("rustc_driver-*.dll")
    for p in (root / "bin/rustc.exe", driver):
        shutil.copyfile(p, tools / p.name)
    if compile_probe:
        shutil.copyfile(linker, tools / linker.name)
        libs = Path("lib/rustlib/x86_64-pc-windows-msvc/lib")
        destination = TREE / "rust" / libs
        destination.mkdir(parents=True, exist_ok=True)
        for prefix in rust_libraries(compile_probe):
            for extension in ("rlib", "rmeta"):
                (source,) = (root / libs).glob(f"lib{prefix}-*.{extension}")
                shutil.copyfile(source, destination / source.name)
        shutil.copyfile(ROOT / "target/user/kernel32.lib", TREE / "kernel32.lib")
        if compile_probe == "std":
            (dll,) = (root / libs).glob("std-*.dll")
            shutil.copyfile(dll, TREE / dll.name)
            shutil.copyfile(dll.with_suffix(".dll.lib"), TREE / "ruststd.lib")
        if compile_probe == "driver":
            shutil.copyfile(ROOT / "scripts/fixtures/rust_driver.rs", TREE / "driver.rs")
            shutil.copyfile(ROOT / "scripts/fixtures/rust_driver_abi.rs", TREE / "rust_driver_abi.rs")
            shutil.copyfile(ROOT / "kernel/src/drivers/wlan/iwl6300/beacon.rs", TREE / "beacon.rs")
        else:
            sample = "rust_std.rs" if compile_probe == "std" else "rust_hello.rs"
            shutil.copyfile(ROOT / "scripts/fixtures" / sample, TREE / "hello.rs")
    if compile_probe == "cargo":
        stage_cargo(root, tools)
    exe = OUT / "rt.exe"
    subprocess.run(["rustc", "--edition=2024", "-O", "-Cpanic=abort", "-Clto=fat", "-Ccodegen-units=1", f"-Clinker={linker}",
                    *(["--cfg", "compile_probe"] if compile_probe else []),
                    *(["--cfg", "std_probe"] if compile_probe == "std" else []),
                    *(["--cfg", "driver_probe"] if compile_probe == "driver" else []),
                    *(["--cfg", "cargo_probe"] if compile_probe == "cargo" else []),
                    "-Clink-arg=/entry:start", "-Clink-arg=/nodefaultlib",
                    "-Clink-arg=/subsystem:console", "scripts/fixtures/rust_host.rs",
                    "-o", exe], check=True)
    shutil.copyfile(exe, TREE / exe.name)
    validate_tree(compile_probe)
    exe = TREE / exe.name
    version_tool = "cargo.exe" if compile_probe == "cargo" else "rustc.exe"
    version = subprocess.check_output([tools / version_tool, "--version"], text=True).strip()
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        # Keep Windows compiler outputs entirely outside the boot tree.
        reference = Path(directory) / "tree"
        shutil.copytree(TREE, reference)
        result = subprocess.run([reference / exe.name], capture_output=True, timeout=40, text=True)
    print(result.stdout, flush=True)
    result.check_returncode()
    expected = transcript(version, reference / "rust", compile_probe)
    if result.stdout != expected:
        raise RuntimeError(f"Unexpected Windows compiler output, expected {expected!r}")
    (OUT / "version.txt").write_text(version, encoding="utf-8")


def guest(work, kvm, compile_probe, console, keep_iso, *, built_iso=None, program="rt"):
    if built_iso is None:
        validate_tree(compile_probe)
        iso = keep_iso or work / "rust.iso"
        subprocess.run([sys.executable, "-B", "scripts/image.py", ROOT,
                        "--output", iso, "--fixture-tree", TREE], check=True)
    else:
        iso = built_iso
    disk = create(work / "data.raw")
    serial = work / "serial.log"
    qmp = work / "qmp"
    args = ["qemu-system-x86_64", "-machine", "pc", "-m", "2048M",
            "-cpu", "host" if kvm else "max", "-accel", "kvm" if kvm else "tcg",
            "-smp", "2", "-cdrom", iso, "-boot", "order=d", "-vga", "std",
            "-drive", f"file={disk},format=raw,if=ide,index=0",
            "-nic", "none", "-display", "none", "-serial", f"file:{serial}",
            "-qmp", f"unix:{qmp},server=on,wait=off", "-monitor", "none", "-no-reboot"]
    scratch = compile_probe in ("cargo", "driver")
    if scratch:
        volume = work / "work.raw"
        with volume.open("xb") as file:
            file.truncate(64 * 1024 * 1024)
        subprocess.run(["mkfs.fat", "-F", "32", "-s", "1", str(volume)], check=True)
        args.extend(["-drive", f"file={volume},format=raw,if=none,id=work",
                     "-device", "virtio-blk-pci,drive=work,disable-modern=on"])
    with subprocess.Popen(args) as vm, socket.socket(socket.AF_UNIX) as sock:
        try:
            sock.settimeout(15)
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
                    deadline = time.monotonic() + (900 if compile_probe == 'cargo' else 300)
                    while vm.poll() is None and time.monotonic() < deadline:
                        log = serial.read_text(errors="replace") if serial.exists() else ""
                        match = re.search(pattern, log[start:])
                        if match:
                            print(match.group(), flush=True)
                            return match
                        time.sleep(.25)
                    raise RuntimeError(f"Missing {pattern}\n{log[-1800:]}")

                def key(name):
                    request(stream, "human-monitor-command", **{"command-line": "sendkey " + name + " 70"})
                    time.sleep(.22)

                wait("compositor present pid=")
                time.sleep(2)
                key("meta_l-r")
                wait("desktop PE role=1")
                time.sleep(1.5)
                if console:
                    for name in "spc ctrl-a c m d ret".split():
                        key(name)
                    wait("window created role=4")
                    time.sleep(2)
                    keys = {" ": "spc", ".": "dot", "-": "minus", "\\": "backslash", ":": "shift-semicolon"}
                    for char in r"c:\rust\bin\rustc.exe --version":
                        key(keys.get(char, char))
                    start = len(serial.read_text(errors="replace"))
                    key("ret")
                    pid = wait(r"desktop PE role=4 pid=(\d+)\s", start).group(1)
                    wait(rf"desktop process exited pid={pid} status=0 mappings_retired=true", start)
                    time.sleep(2)
                    shot = work / "console.ppm"
                    request(stream, "screendump", filename=str(shot))
                    shutil.copyfile(shot, OUT / "console.ppm")
                    request(stream, "quit")
                    vm.wait(8)
                    return
                keys = "spc ctrl-a c shift-semicolon backslash " + " ".join(program) + " dot e x e"
                if scratch:
                    keys += " spc minus d"
                for name in keys.split():
                    key(name)
                start = len(serial.read_text(errors="replace"))
                key("ret")
                pid = wait(r"desktop PE role=4 pid=(\d+)\s", start).group(1)
                exit_line = wait(rf"desktop process exited pid={pid} status=\S+ mappings_retired=\w+", start)
                log = serial.read_text(errors="replace")[start:]
                chunks = re.findall(rf'debug A pid={pid} "((?:[^"\\\n]|\\.)*)"', log)
                output = "".join(bytes(chunk, "ascii").decode("unicode_escape")
                                 for chunk in chunks).replace("\r\n", "\n")
                print(output, flush=True)
                version = (OUT / "version.txt").read_text(encoding="utf-8")
                children = re.findall(r"desktop PE role=4 pid=(\d+)\s", log)
                count_ok = (len(children) >= 6 if compile_probe == "cargo"
                            else len(children) == (5 if compile_probe == "driver" else 7 if compile_probe else 4))
                if (output != transcript(version, r"C:\rust", compile_probe)
                        or "status=0 mappings_retired=true" not in exit_line.group()
                        or not count_ok
                        or any(f"desktop process exited pid={child} status=0 mappings_retired=true"
                               not in log for child in children)):
                    raise RuntimeError("compiler probe failed")
                request(stream, "quit")
                vm.wait(8)
        finally:
            if vm.poll() is None:
                vm.kill()
                vm.wait()
            if serial.exists():
                shutil.copyfile(serial, OUT / ("console.log" if console else "serial.log"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prepare", action="store_true")
    parser.add_argument("--kvm", action="store_true")
    sample = parser.add_mutually_exclusive_group()
    sample.add_argument("--compile", action="store_const", const="core")
    sample.add_argument("--std", dest="compile", action="store_const", const="std")
    sample.add_argument("--driver", dest="compile", action="store_const", const="driver")
    sample.add_argument("--cargo", dest="compile", action="store_const", const="cargo")
    parser.add_argument("--console", action="store_true")
    parser.add_argument("--keep-iso", type=Path,
                        help="Save the tested private image at a new path below target")
    args = parser.parse_args()
    if args.keep_iso and (args.keep_iso.is_absolute() or ".." in args.keep_iso.parts
                          or args.keep_iso.parts[:1] != ("target",)
                          or args.keep_iso.suffix != ".iso" or args.keep_iso.exists() or args.prepare):
        parser.error("--keep-iso requires a new target/*.iso path and a guest run")
    if args.compile:
        OUT = ROOT / ("target/rust-compile" if args.compile == "core" else f"target/rust-{args.compile}")
        TREE = OUT / "tree"
    if Path.cwd() != ROOT:
        parser.error("run from repository root")
    if os.name == "nt":
        prepare(args.compile)
        if not args.prepare:
            subprocess.run(["wsl", "-d", "Debian", "--", "python3", "-B", "scripts/verify_rust_host.py",
                            *(["--kvm"] if args.kvm else []), *(["--compile" if args.compile == "core" else "--" + args.compile] if args.compile else []),
                            *(["--console"] if args.console else []),
                            *(["--keep-iso", args.keep_iso.as_posix()] if args.keep_iso else [])], check=True)
    else:
        with tempfile.TemporaryDirectory(prefix="rust-host-") as work:
            guest(Path(work), args.kvm, args.compile, args.console, args.keep_iso)
