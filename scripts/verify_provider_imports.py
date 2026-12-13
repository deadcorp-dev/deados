"""Run one AMD64 provider probe on Windows and compare its output under WSL."""
import argparse
import difflib
import hashlib
from pathlib import Path
import re
import socket
import subprocess
import sys
import tempfile
import time
from check_imports import check
from verify_hda import read_samples
from storage_image import create
from verify_compositor import request

ROOT = Path(__file__).resolve().parents[1]
OUT = Path("target/provider-probe")
EXE = OUT / "ct.exe"
SECTION = OUT / "section.bin"
PRIVATE = [OUT / "altered" / f"deados_private_{name}.dll" for name in ("dep", "top")]
REFERENCE = OUT / "windows.txt"
MODULES = Path("user/tests/modules")


def fingerprint():
    digest = hashlib.sha256()
    for path in [*sorted(MODULES.glob("provider_*")), Path("user/win32/src/stack.S"), EXE, SECTION, *PRIVATE]:
        digest.update(path.read_bytes())
    return digest.hexdigest()


def reference(wsl):
    OUT.mkdir(exist_ok=True, parents=True)
    checksum = OUT / "inputs.sha256"
    if (EXE.exists() and SECTION.exists() and all(p.is_file() for p in PRIVATE) and REFERENCE.exists()
            and checksum.exists() and checksum.read_text() == fingerprint()):
        return
    section = bytearray(9 * 1024 * 1024 + 17)
    boundary = 8 * 1024 * 1024
    section[boundary - 1:boundary + 1] = b"AB"
    section[-1] = 67
    SECTION.write_bytes(section)
    obj = OUT / "version.obj"
    subprocess.run([*wsl, "x86_64-w64-mingw32-windres", "--preprocessor=cpp",
                    "-i", str(MODULES.as_posix()) + "/provider_version.rc",
                    "-O", "coff", "-o", obj.as_posix()], check=True)
    rust = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    target = "x86_64-pc-windows-msvc"
    linker = rust / "lib/rustlib" / target / "bin/rust-lld.exe"
    PRIVATE[0].parent.mkdir(exist_ok=True)
    for i, dll in enumerate(PRIVATE):
        subprocess.run(["rustc", "--edition", "2024", "--target", target, "-Cpanic=abort",
                        "--crate-type", "cdylib", "-Copt-level=2", f"-Clinker={linker}",
                        "-Clink-arg=/noentry", "-Clink-arg=/nodefaultlib",
                        f"-Clink-arg=/base:{0x1D0000000 + 0x1000000 * i:#x}",
                        *(["--cfg", "dependency"] if i == 0 else []),
                        MODULES / "provider_altered.rs", "-o", dll], check=True)
    subprocess.run(["rustc", "--edition", "2024", "--target", target, "-Cpanic=abort",
                    "-Copt-level=2", "-Clto=fat", "-Ccodegen-units=1", f"-Clinker={linker}",
                    "-Clink-arg=/entry:start", "-Clink-arg=/nodefaultlib",
                    "-Clink-arg=/subsystem:console", "-Clink-arg=/stack:524288,65536",
                    f"-Clink-arg={obj}", MODULES / "provider_imports.rs", "-o", EXE], check=True)
    # A private, hidden Windows console keeps the parent/child attachment
    # test off the caller's screen buffer. Stdout remains a capture pipe.
    result = subprocess.run([EXE.resolve()], capture_output=True, timeout=60, text=True,
                            creationflags=subprocess.CREATE_NO_WINDOW)
    if result.returncode or "failures=00000000" not in result.stdout:
        raise RuntimeError(f"Windows exit {result.returncode}\n{result.stdout}")
    REFERENCE.write_text(result.stdout, encoding="utf-8")
    checksum.write_text(fingerprint())


def exercise(vm, stream, serial):
    def wait(pattern, start=0):
        deadline = time.monotonic() + 90
        while vm.poll() is None and time.monotonic() < deadline:
            data = serial.read_text(errors="replace") if serial.exists() else ""
            match = re.search(pattern, data[start:])
            if match:
                return match
            time.sleep(.15)
        raise RuntimeError(f"guest did not reach {pattern}")

    def key(name):
        result = request(stream, "human-monitor-command", **{"command-line": "sendkey " + name + " 90"})
        if result:
            raise RuntimeError(result)
        time.sleep(.35)

    stream.readline()
    request(stream, "qmp_capabilities")
    wait("compositor present pid=")
    time.sleep(3)
    key("meta_l-r")
    wait("desktop PE role=1")
    time.sleep(2.4)
    for name in "spc ctrl-a c shift-semicolon backslash c t dot e x e spc g".split():
        key(name)
    start = len(serial.read_text(errors="replace"))
    key("ret")
    pid = wait(r"desktop PE role=4 pid=(\d+)\s", start).group(1)
    exit_line = wait(rf"desktop process exited pid={pid} status=\S+ mappings_retired=(?:true|false)", start)
    data = serial.read_text(errors="replace")[start:]
    guest = re.findall(rf'debug A pid={pid} "([^"\\]+)\\n"', data)
    if "render-only=00000001" not in guest:
        raise RuntimeError("expected render-only guest HDA profile")
    guest.remove("render-only=00000001")
    ports = [v for v in guest if v.startswith("serial-")]
    if len(ports) != 12 or any(not v.endswith("=00000001") for v in ports):
        raise RuntimeError(f"Virtual serial failure {ports}")
    print(f"{len(ports)} serial checks passed in the guest")
    guest = [v for v in guest if not v.startswith("serial-")]
    services = [v for v in guest if v.startswith("svc-")]
    if len(services) != 7 or any(not v.endswith("=00000001") for v in services):
        raise RuntimeError(f"Local service lookup failure {services}")
    print(f"{len(services)} local service checks passed in the guest")
    guest = [v for v in guest if not v.startswith("svc-")]
    policy = [v for v in guest if v.startswith("gp-")]
    if len(policy) != 5 or any(not v.endswith("=00000001") for v in policy):
        raise RuntimeError(f"Group Policy service absence failure {policy}")
    print(f"{len(policy)} policy checks passed in the guest")
    guest = [v for v in guest if not v.startswith("gp-")]
    offline = [v for v in guest if v.startswith("offline.")]
    if len(offline) != 4 or any(not v.endswith("=00000001") for v in offline):
        raise RuntimeError(f"Offline network failure {offline}")
    print(f"{len(offline)} offline network checks passed in the guest")
    guest = [v for v in guest if not v.startswith("offline.")]
    cable = [v for v in guest if v.startswith("cable-")]
    if len(cable) != 11 or any(not v.endswith("=00000001") for v in cable):
        raise RuntimeError(f"MIDI loopback failure {cable}")
    print(f"{len(cable)} MIDI loopback checks passed in the guest")
    guest = [v for v in guest if not v.startswith("cable-")]
    expected = REFERENCE.read_text(encoding="utf-8").splitlines()
    # The documented ModifiedId change can differ from the Windows
    # observation after removing the last assigned privilege. Keep the
    # observed flag in the reference and enforce the contract in the guest.
    key = "stats.modified="
    observed = [v for v in expected if v.startswith(key)]
    actual = [v for v in guest if v.startswith(key)]
    if observed not in ([key + "00000000"], [key + "00000001"]) or actual != [key + "00000001"]:
        raise RuntimeError(f"Unexpected token modification flags {observed} {actual}")
    print(f"ModifiedId changed after removal, Windows {observed[0][-1]}, guest {actual[0][-1]}")
    guest = [v for v in guest if not v.startswith(key)]
    expected = [v for v in expected if not v.startswith(key)]
    if not guest or expected != guest or "status=0 mappings_retired=true" not in exit_line.group():
        print("\n".join(difflib.unified_diff(expected, guest, "Windows", "DeadOS", lineterm="")))
        raise RuntimeError(exit_line.group())
    print(f"{len(guest)} outputs matched. {exit_line.group()}")


def guest(directory):
    iso = directory / "verify.iso"
    subprocess.run([sys.executable, "-B", "scripts/image.py", ROOT,
                    "--output", iso, "--provider-fixture", EXE], check=True)
    disk = create(directory / "test.raw")
    serial = directory / "serial.log"
    qmp = directory / "qmp"
    args = ["qemu-system-x86_64", "-machine", "pc", "-cpu", "max", "-smp", "2",
            "-m", "512M", "-vga", "std", "-boot", "order=d", "-cdrom", iso,
            "-nic", "none", "-display", "none", "-serial", f"file:{serial}",
            "-qmp", f"unix:{qmp},server=on,wait=off", "-monitor", "none", "-no-reboot",
            "-audiodev", f"wav,id=sink,path={directory}/audio.wav,out.frequency=48000",
            "-device", "intel-hda,id=sound", "-device", "hda-output,bus=sound.0,audiodev=sink",
            "-drive", f"file={disk},format=raw,if=ide,index=0"]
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
                exercise(vm, stream, serial)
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
                (OUT / "serial.log").write_bytes(serial.read_bytes())
    (OUT / "capture.wav").write_bytes((directory / "audio.wav").read_bytes())
    check_capture(OUT / "capture.wav")


def check_capture(path):
    # QEMU applies mixer gain. Validate the stereo signal, including
    # polarity, amplitude range and repeated 1 kHz cycles after mixing.
    data = read_samples(path)
    left = data[::2]
    if left != data[1::2]:
        raise RuntimeError("channels disagree")
    for start in range(0, len(left) - 1199, 1200):
        block = left[start:start + 1200]
        crossings = sum(a <= 0 < b for a, b in zip(block, block[1:]))
        if 24 <= crossings <= 26 and min(block) < -100 and max(block) > 100:
            print("Verified 1 kHz WinMM signal at 48 kHz stereo")
            return
    raise RuntimeError(f"missing WinMM square wave in {len(left)} frames")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--distribution", default="Debian")
    args = parser.parse_args()
    if Path.cwd() != ROOT:
        parser.error("run from the repository root")
    if sys.platform == "win32":
        wsl = ["wsl.exe", "-d", args.distribution, "--"]
        reference(wsl)
        if check(ROOT / "docs/audits/chrome-imports.txt", ROOT / "target/user", False, EXE):
            raise RuntimeError("The provider or comparison probe is missing recorded imports")
        subprocess.run([*wsl, "python3", "-B", "scripts/verify_provider_imports.py"], check=True)
    else:
        with tempfile.TemporaryDirectory() as work:
            guest(Path(work))
