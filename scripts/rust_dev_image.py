"""Assemble the private Cargo, receiver reload and Codex development ISO."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

import verify_rust_host as probe

ROOT = probe.ROOT


def profile(name):
    probe.OUT = ROOT / f"target/rust-{name}"
    probe.TREE = probe.OUT / "tree"
    probe.validate_tree(name)
    return probe.TREE


def assemble(work, args):
    tree = work / "tree"
    shutil.copytree(profile("cargo"), tree)
    driver = profile("driver")
    for name in ("driver.rs", "beacon.rs", "rust_driver_abi.rs", "rt.exe"):
        shutil.copyfile(driver / name, tree / ("reload.exe" if name == "rt.exe" else name))
    shutil.copyfile(ROOT / "target/devlink/dc.exe", tree / "dc.exe")
    shutil.copyfile(ROOT / "target/user-build/x86_64-pc-windows-msvc/release/triangle.exe",
                    tree / "triangle.exe")
    if args.pair:
        raw = args.pair.read_bytes()
        if len(raw) != 38 or raw[6:] == bytes(32):
            raise ValueError("Invalid pairing file")
        (tree / "link.bin").write_bytes(raw)
    iso = work / "private.iso"
    subprocess.run([sys.executable, "-B", "scripts/image.py", ROOT,
                    "--output", iso, "--fixture-tree", tree, "--dev-lab",
                    *(["--iwl6300-lab", "--wlan-firmware", "8086:4238", args.iwl6300_lab]
                      if args.iwl6300_lab else [])], check=True)
    if args.dns:
        import verify_devlink
        folder = work / "dns"
        folder.mkdir()
        verify_devlink.guest(folder, None, [], False, built_iso=iso)
    if args.test:
        for name, program in (("driver", "reload"), ("cargo", "rt")):
            profile(name)
            folder = work / name
            folder.mkdir()
            probe.guest(folder, False, name, False, None, built_iso=iso, program=program)
            shutil.copyfile(probe.OUT / "serial.log", ROOT / f"target/rust-dev-{name}.log")
    with iso.open("rb") as source, args.output.open("xb") as target:
        shutil.copyfileobj(source, target)
    with args.output.open("rb") as file:
        print(args.output, file.seek(0, 2), "bytes")
        file.seek(0)
        print("SHA256", hashlib.file_digest(file, "sha256").hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--dns", action="store_true", help="Verify guest DNS against example.com")
    parser.add_argument("--test", action="store_true", help="Boot twice on fresh disposable disks")
    parser.add_argument("--intel-blt", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--intel-rcs", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--iwl6300-lab", type=Path, metavar="FIRMWARE",
                        help="Stage Intel 6300 firmware for on-demand lab tests")
    parser.add_argument("--pair", type=Path, help="Explicitly include a private bridge pairing file")
    args = parser.parse_args()
    if (Path.cwd() != ROOT or args.output.parent != Path("target") or args.output.suffix != ".iso"
            or args.output.exists() or args.output.is_symlink()):
        parser.error("Run from the root with a new target/NAME.iso output")
    if args.iwl6300_lab:
        fw = args.iwl6300_lab
        if fw.is_absolute() or not fw.is_file() or fw.is_symlink():
            parser.error("Use a checkout-relative Intel firmware file")
        with fw.open("rb") as file:
            if hashlib.file_digest(file, "sha256").hexdigest() != (
                    "5babe59eda1022a45b2ae0460e13302eff0b3575b776e86fa68e50dfce62f94f"):
                parser.error("Expected the supported iwlwifi-6000-4.ucode image")
    if args.pair and (args.pair.parent != Path("target") or not args.pair.is_file()
                      or args.pair.is_symlink()):
        parser.error("Use a local target/NAME.bin file made by dev_bridge.py")
    if os.name == "nt":
        for name in ("driver", "cargo"):
            subprocess.run([sys.executable, "-B", "scripts/verify_rust_host.py",
                            "--prepare", f"--{name}"], check=True)
        from verify_devlink import build
        build()
        subprocess.run(["wsl", "-d", "Debian", "--", "python3", "-B", "scripts/rust_dev_image.py",
                        args.output.as_posix(), *(["--test"] if args.test else []), *(["--dns"] if args.dns else []),
                        *(["--pair", args.pair.as_posix()] if args.pair else []),
                        *(["--iwl6300-lab", args.iwl6300_lab.as_posix()] if args.iwl6300_lab else [])],
                       check=True)
    else:
        with tempfile.TemporaryDirectory(prefix="rust-dev-") as work:
            assemble(Path(work), args)
