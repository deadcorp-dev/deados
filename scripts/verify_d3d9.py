"""Run the standalone D3D9 HAL probe against both ordinary DeadOS runtimes."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile

from verify_d3d11 import ROOT, d3d9_shaders, sdk_tools


OUT = ROOT / "target/d3d9"


def compile_probe(tree, arch):
    vc, kit, sdk = sdk_tools()
    d3d9_shaders(tree.parent, kit / "bin" / sdk.name / "x64/fxc.exe")
    exe = tree / "d9.exe"
    subprocess.run([
        vc / "bin/Hostx64" / arch / "cl.exe", "/nologo", "/O2", "/GS-", "/GR-", "/Zl", "/Oi", "/std:c++17",
        *("/I" + str(p) for p in (tree.parent, vc / "include", sdk / "shared", sdk / "um", sdk / "ucrt")),
        "/DDEADOS_GRAPHICS_SUITE", "/Fo" + str(tree.parent) + "/", "/Fe" + str(exe),
        "user/tests/modules/d3d9.cpp", "user/tests/modules/d3d9_start.cpp",
        "/link", "/nodefaultlib", "/entry:start", "/subsystem:console",
        "/libpath:" + str(kit / "Lib" / sdk.name / "um" / arch),
        "d3d9.lib", "user32.lib", "kernel32.lib", "/Brepro",
    ], cwd=ROOT, check=True)
    return exe


def verify(arch, args):
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        work = Path(directory)
        tree = work / "tree"
        tree.mkdir()
        exe = compile_probe(tree, arch)
        digest = hashlib.sha256(exe.read_bytes()).hexdigest()
        version = subprocess.check_output(["cmd.exe", "/d", "/c", "ver"], text=True).strip()
        key = hashlib.sha256((digest + version).encode()).hexdigest()[:20]
        reference = OUT / f"{arch}-{key}.txt"
        if args.refresh or not reference.exists():
            result = subprocess.run([exe], cwd=work, capture_output=True, timeout=30)
            if result.returncode or not result.stdout:
                raise RuntimeError(f"Windows exit {result.returncode}\n{result.stdout.decode(errors='replace')}")
            reference.write_bytes(result.stdout)
        print(version, arch, digest, len(reference.read_bytes().splitlines()), "checks", flush=True)
        if args.windows_only:
            return

        def relative(path):
            return path.relative_to(ROOT).as_posix()

        wsl = ["wsl", "-d", args.distro, "--", "python3", "-B"]
        iso = work / "probe.iso"
        subprocess.run([*wsl, "scripts/image.py", ".", "--fixture-tree", relative(tree),
                        "--output", relative(iso)], cwd=ROOT, check=True)
        subprocess.run([*wsl, "scripts/verify_compositor.py", relative(iso),
                        "--d9-reference", relative(reference)], cwd=ROOT, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--distro", default="Debian")
    parser.add_argument("--arch", choices=("x86", "x64"))
    parser.add_argument("--refresh", action="store_true", help="Replace cached Windows results after a driver change")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--reuse-build", action="store_true")
    mode.add_argument("--windows-only", action="store_true")
    args = parser.parse_args()
    OUT.mkdir(exist_ok=True, parents=True)
    if not args.reuse_build and not args.windows_only:
        subprocess.run([sys.executable, "-B", "scripts/build.py"], cwd=ROOT, check=True)
    for arch in ([args.arch] if args.arch else ["x64", "x86"]):
        verify(arch, args)


if __name__ == "__main__":
    main()
