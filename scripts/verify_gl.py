"""Compare WGL probes on Windows x64 and a disposable DeadOS QEMU desktop."""

import argparse
import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile

import runtime


ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target" / "wgl"
TARGET = "x86_64-pc-windows-msvc"


def compile_fixture(tree, source, name, env=None):
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
    linker = Path(sysroot) / "lib" / "rustlib" / TARGET / "bin" / "rust-lld.exe"
    bindings = tree.parent / "libwin32.rlib"
    exe = tree / name
    rustc = ["rustc", "--edition", "2024", "--target", TARGET, "-Cpanic=abort", "-Copt-level=2"]
    subprocess.run([*rustc, "--crate-name", "win32", "--crate-type", "rlib", "-Cembed-bitcode=yes",
                    "user/bindings/src/lib.rs", "-o", bindings], cwd=ROOT, check=True)
    subprocess.run([*rustc, "--extern", f"win32={bindings}", "-Clto=fat", "-Ccodegen-units=1",
                    f"-Clinker={linker}", "-Clink-arg=/entry:start", "-Clink-arg=/nodefaultlib",
                    "-Clink-arg=/subsystem:console", "-Clink-arg=/stack:524288,65536",
                    "-Clink-arg=/debug:none", "-Clink-arg=/Brepro", source, "-o", exe],
                   cwd=ROOT, check=True, env=env)
    return exe


def compile_probe(tree, probe):
    return compile_fixture(tree, f"user/tests/modules/gl_{probe}.rs", "gl.exe")


def verify(probe, args):
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        work = Path(directory)
        tree = work / "tree"
        tree.mkdir()
        exe = compile_probe(tree, probe)
        digest = hashlib.sha256(exe.read_bytes()).hexdigest()
        version = subprocess.check_output(["cmd.exe", "/d", "/c", "ver"], text=True).strip()
        key = hashlib.sha256((digest + version).encode()).hexdigest()[:20]
        reference = OUT / f"{probe}-{key}.txt"
        print(probe, version, "x64", digest, flush=True)
        if args.refresh or not reference.exists():
            result = subprocess.run([exe], cwd=work, capture_output=True, timeout=60)
            if result.returncode or not result.stdout:
                raise RuntimeError(f"Windows exit {result.returncode}\\n{result.stdout.decode(errors='replace')}")
            reference.write_bytes(result.stdout)
        print(reference, len(reference.read_bytes().splitlines()), "checks", flush=True)
        if args.windows_only:
            return

        def relative(path):
            return path.relative_to(ROOT).as_posix()

        wsl = ["wsl", "-d", args.distro, "--", "python3", "-B"]
        iso = work / "probe.iso"
        private = []
        if args.coverage:
            feature = args.coverage + "-coverage"
            dll, _ = runtime.compile_runtime("x64", ROOT / "target/d3d11-lab" / feature / "runtime", features=(feature,))
            private = ["--d3d11-lab-runtime", relative(dll)]
        subprocess.run([*wsl, "scripts/image.py", ".", "--dev-lab", "--fixture-tree", relative(tree),
                        *private, "--output", relative(iso)], cwd=ROOT, check=True)
        subprocess.run([*wsl, "scripts/verify_compositor.py", relative(iso),
                        "--gl-reference", relative(reference),
                        *(["--coverage", args.coverage] if args.coverage else [])], cwd=ROOT, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("probes", nargs="+", choices=("fixed", "depth", "shader", "framebuffer", "instances"))
    parser.add_argument("--coverage", choices=("reference", "gen6"), help="Exercise reference tiles or Gen6 fallback on QEMU")
    parser.add_argument("--distro", default="Debian")
    parser.add_argument("--refresh", action="store_true", help="Refresh Windows results after a GL driver change")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--windows-only", action="store_true")
    mode.add_argument("--reuse-build", action="store_true", help="Reuse an up-to-date scripts/build.py build")
    args = parser.parse_args()
    if args.coverage and (not set(args.probes) <= {"instances", "framebuffer"} or args.windows_only):
        parser.error("--coverage requires instances or framebuffer guest probes")
    if not args.reuse_build and not args.windows_only:
        subprocess.run([sys.executable, "-B", "scripts/build.py"], cwd=ROOT, check=True)
    OUT.mkdir(parents=True, exist_ok=True)
    for probe in args.probes:
        verify(probe, args)


if __name__ == "__main__":
    main()
