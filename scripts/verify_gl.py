"""Compare x64 or x86 WGL probes on Windows and a disposable DeadOS QEMU desktop."""

import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile

import runtime
import verify_compositor


ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target" / "wgl"
VIRGL_PROBES = (
    "blend", "context", "pixels", "matrices", "storage", "compute", "replay", "textures", "lists", "sync", "sampler", "indirect", "vertex",
    "window", "present", "locations", "bindings", "multitexture", "immediate", "transform", "lighting", "bitmap", "rectangle", "copy", "line", "recttex", "rectstream", "texbuffer", "intattrib",
)


def compile_fixture(tree, source, name, env=None, *, arch="x64"):
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
    host = runtime.MACHINES["x64"]["target"]
    linker = Path(sysroot) / "lib" / "rustlib" / host / "bin" / "rust-lld.exe"
    bindings = tree.parent / "libwin32.rlib"
    exe = tree / name
    rustc = ["rustc", "--edition", "2024", "--target", runtime.MACHINES[arch]["target"],
             "-Cpanic=abort", "-Copt-level=2"]
    subprocess.run([*rustc, "--crate-name", "win32", "--crate-type", "rlib", "-Cembed-bitcode=yes",
                    "user/bindings/src/lib.rs", "-o", bindings], cwd=ROOT, check=True)
    if arch == "x86":
        # i686 can lower fixed-size copies to a C call even with LTO.
        memory = tree.parent / "memory.obj"
        subprocess.run([*rustc, "--crate-type=lib", "--emit=obj", "user/msvcrt/src/memory.rs",
                        "-o", memory], cwd=ROOT, check=True)
        rustc.append(f"-Clink-arg={memory}")
    subprocess.run([*rustc, "--extern", f"win32={bindings}", "-Clto=fat", "-Ccodegen-units=1",
                    f"-Clinker={linker}", "-Clink-arg=/entry:start", "-Clink-arg=/nodefaultlib",
                    "-Clink-arg=/subsystem:console", "-Clink-arg=/stack:524288,65536",
                    "-Clink-arg=/debug:none", "-Clink-arg=/Brepro", source, "-o", exe],
                   cwd=ROOT, check=True, env=env)
    return exe


def compile_probe(tree, probe, arch="x64", frames=6, reset=False, concurrent=False, ranges=False, launches=1,
                  second=False):
    env = None
    if probe in ("recttex", "rectstream"):
        env = dict(os.environ, DEADOS_GL_RECT_STREAM="1" if probe == "rectstream" else "0")
        probe = "recttex"
    if probe == "compute":
        env = dict(os.environ, DEADOS_GL_FRAMES=str(frames), DEADOS_GL_WORKERS=str(launches), DEADOS_GL_RESET=str(int(reset)),
                   DEADOS_GL_SECOND=str(int(second)), DEADOS_GL_CONCURRENT=str(int(concurrent)), DEADOS_GL_RANGES=str(int(ranges)))
    return compile_fixture(tree, f"user/tests/modules/gl_{probe}.rs", "gl.exe", env, arch=arch)


def verify(probe, args):
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        work = Path(directory)
        tree = work / "tree"
        tree.mkdir()
        exe = compile_probe(tree, probe, args.arch, args.frames, args.reset_test, args.concurrent, args.range_stress, args.worker_launches,
                            args.second_worker)
        digest = hashlib.sha256(exe.read_bytes()).hexdigest()
        version = subprocess.check_output(["cmd.exe", "/d", "/c", "ver"], text=True).strip()
        key = hashlib.sha256((digest + version).encode()).hexdigest()[:20]
        reference = OUT / f"{probe}-{key}.txt"
        print(probe, version, args.arch, digest, flush=True)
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

        distro = ["wsl", "-d", args.distro, "--"]
        wsl = [*distro, "python3", "-B"]
        iso = work / "probe.iso"
        private = ["--virgl-kernel", args.kernel] if args.kernel and probe == "compute" else []
        if args.coverage:
            feature = args.coverage + "-coverage"
            dll, _ = runtime.compile_runtime("x64", ROOT / "target/d3d11-lab" / feature / "runtime", features=(feature,))
            private = ["--d3d11-lab-runtime", relative(dll)]
        subprocess.run([*wsl, "scripts/image.py", ".", "--dev-lab", "--fixture-tree", relative(tree),
                        *private, "--output", relative(iso)], cwd=ROOT, check=True)
        for trial in range(1, args.trials + 1):
            if args.trials > 1:
                print(f"{probe} {args.arch} guest trial {trial}/{args.trials}", flush=True)
            subprocess.run([*verify_compositor.verifier(distro, args.qemu, args.virgl), relative(iso),
                            "--memory-mib", str(args.memory_mib),
                            "--gl-reference", relative(reference), "--gl-arch", args.arch,
                            *(["--stream-frames", str(args.frames)] if probe == "compute" else []),
                            *(["--trace-dir", args.trace_dir] if args.trace_dir else []),
                            *(["--require-compute"] if args.virgl and probe == "compute" else []),
                            *(["--coverage", args.coverage] if args.coverage else [])], cwd=ROOT, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("probes", nargs="+", choices=(
        "fixed", "depth", "shader", "blend", "framebuffer", "packed", "multisample", "context", "pixels",
        "matrices", "storage", "compute", "replay", "textures", "lists", "sync", "sampler", "instances", "indirect", "vertex",
        "window", "present", "locations", "bindings", "multitexture", "immediate", "transform", "lighting", "bitmap", "rectangle", "copy", "line", "recttex", "rectstream", "texbuffer", "intattrib",
    ))
    parser.add_argument("--coverage", choices=("reference", "gen6"), help="Exercise reference tiles or Gen6 fallback on QEMU")
    parser.add_argument("--distro", default="Debian")
    parser.add_argument("--arch", choices=("x86", "x64"), default="x64")
    parser.add_argument("--qemu", type=Path, help="Run the guest with a local QEMU executable outside WSL")
    parser.add_argument("--virgl", action="store_true",
                        help="Check device submissions for " + ", ".join(VIRGL_PROBES))
    parser.add_argument("--trace-dir", type=Path,
                        help="Save a private serial trace per VM and sample Windows VirGL host counters")
    parser.add_argument("--concurrent", action="store_true",
                        help="Run an independent compute client throughout the frame sequence")
    parser.add_argument("--reference-profile", action="store_true",
                        help="Use the saved profile kernel in target/virgl-reference for a paired comparison")
    parser.add_argument("--reset-test", action="store_true",
                        help="Check recovery with a virgl-reset-test kernel and a separate warm-up dispatch")
    parser.add_argument("--range-stress", action="store_true",
                        help="Check 64 independent full-size compute and update chains before rendering")
    parser.add_argument("--second-worker", action="store_true",
                        help="Keep a second independent compute worker active throughout the concurrent run")
    parser.add_argument("--worker-launches", type=int, choices=range(1, 17), default=1, metavar="N",
                        help="Launch 1 to 16 sequential workers in one guest, keeping the last active during frames")
    parser.add_argument("--memory-mib", type=int, choices=(512, 768, 1024, 2048), default=2048,
                        help="Guest RAM for graphics stress runs")
    parser.add_argument("--frames", type=int, default=6,
                        help="Even compute run length from 6 to 3600. Above 8 use a virgl-profile kernel for hardware verification.")
    parser.add_argument("--trials", type=int, default=1,
                        help="Repeat guest validation with the same probe image and Windows result")
    parser.add_argument("--refresh", action="store_true", help="Refresh Windows results after a GL driver change")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--windows-only", action="store_true")
    mode.add_argument("--reuse-build", action="store_true", help="Reuse an up-to-date scripts/build.py build")
    args = parser.parse_args()
    if (args.worker_launches > 1 or args.second_worker) and not args.concurrent:
        parser.error("--worker-launches and --second-worker require --concurrent")
    if args.range_stress and (args.probes != ["compute"] or not (args.virgl or args.windows_only)):
        parser.error("--range-stress requires compute with --virgl or --windows-only")
    if args.concurrent and (args.probes != ["compute"] or not (args.virgl or args.windows_only)):
        parser.error("--concurrent requires compute with --virgl or --windows-only")
    if args.reset_test and (args.probes != ["compute"] or not (args.virgl or args.windows_only)):
        parser.error("--reset-test requires compute with --virgl or --windows-only")
    if args.frames not in range(6, 3601, 2) or (args.frames != 6 and "compute" not in args.probes):
        parser.error("--frames requires compute and an even count from 6 to 3600")
    if args.trials < 1 or (args.trials != 1 and args.windows_only):
        parser.error("--trials needs a positive guest run count")
    if args.virgl and (not set(args.probes).issubset(VIRGL_PROBES) or args.coverage or args.windows_only):
        parser.error("--virgl requires guest probes without tile instrumentation from " + ", ".join(VIRGL_PROBES))
    if args.coverage and (args.arch != "x64" or args.windows_only
                          or not set(args.probes) <= {"instances", "framebuffer"}):
        parser.error("--coverage requires x64 instances or framebuffer guest probes")
    args.kernel = None
    if args.virgl and (args.reset_test or args.frames > 8):
        args.kernel = "virgl-reset-test" if args.reset_test else "virgl-profile"
    if args.reference_profile:
        if not args.reuse_build or args.kernel != "virgl-profile" or args.probes != ["compute"]:
            parser.error("--reference-profile requires compute --virgl --reuse-build with more than 8 frames and no reset")
        args.kernel = "virgl-reference"
    if not args.reuse_build and not args.windows_only:
        subprocess.run([sys.executable, "-B", "scripts/build.py"], cwd=ROOT, check=True)
        if args.kernel:
            subprocess.run(["cargo", "build", "--release", "--features", args.kernel, "--locked", "--offline",
                            "--target-dir", ROOT / "target" / args.kernel, "-p", "deados-kernel",
                            "--target", "x86_64-unknown-none"], cwd=ROOT, check=True)
    OUT.mkdir(parents=True, exist_ok=True)
    for probe in args.probes:
        verify(probe, args)


if __name__ == "__main__":
    main()
