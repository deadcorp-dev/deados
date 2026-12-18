"""Build a private Gen6 graphics image and test its single-command launcher on VGA."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

import runtime
import verify_d3d11
import verify_devlink
import verify_gl

ROOT = runtime.ROOT


def expected(exe, directory, prefix):
    digest = hashlib.sha256(exe.read_bytes()).hexdigest()
    version = subprocess.check_output(["cmd.exe", "/d", "/c", "ver"], text=True).strip()
    key = hashlib.sha256((digest + version).encode()).hexdigest()[:20]
    reference = directory / f"{prefix}-{key}.txt"
    if not reference.exists():
        result = subprocess.run([exe], cwd=exe.parent.parent, capture_output=True, timeout=100)
        if result.returncode:
            lines = result.stdout.decode(errors="replace").splitlines()
            failed = [line for line in lines if not line.endswith("=1")]
            raise RuntimeError(f"{exe.name} Windows exit {result.returncode} after {len(lines)} checks\n"
                               + "\n".join(failed or lines[-5:]))
        directory.mkdir(parents=True, exist_ok=True)
        reference.write_bytes(result.stdout)
    lines = reference.read_bytes().splitlines()
    if not lines or any(not re.fullmatch(rb"\w+=1", line) for line in lines):
        raise RuntimeError(f"Invalid Windows results in {reference}")
    if exe.name == "d3d.exe":
        # Preserve the raw Windows status in its cache. A guest marker
        # would fail the ordered comparison, even if Windows was hidden.
        hidden = lines.count(b"dxgi_occluded=1")
        if hidden:
            print(f"Windows reported DXGI_STATUS_OCCLUDED on {hidden} frames. Requiring S_OK in guest.")
            lines = [line for line in lines if line != b"dxgi_occluded=1"]
        lines[lines.index(b"compute_advertised=1")] = b"compute_advertised=0"
    print(exe.name, version, digest, len(lines), "checks", flush=True)
    data = exe.parent.parent / f"{exe.stem}.expected"
    data.write_bytes(b"\n".join(lines) + b"\n")
    return str(data)


def replay_shaders(work):
    """Run the same SDK compute bytecode through the provider and Gen6 packet model."""
    externs = []
    for name, folder in (("deados_softgl", "user/softgl"), ("deados_abi", "crates/abi")):
        lib = work / f"lib{name}.rlib"
        subprocess.run(["rustc", "--crate-name", name, "--edition", "2024", "-O", "--crate-type=rlib",
                        folder + "/src/lib.rs", "-o", lib], cwd=ROOT, check=True)
        externs.extend(["--extern", f"{name}={lib}"])
    env = dict(os.environ, DEADOS_CS=str(work / "compute.dxbc"),
               DEADOS_VS=str(work / "vertex.dxbc"), DEADOS_PS=str(work / "pixel.dxbc"),
               DEADOS_GS=str(work / "geometry.dxbc"),
               DEADOS_COMPUTE40=str(work / "compute40.dxbc"), DEADOS_BITS=str(work / "bits.dxbc"),
               DEADOS_RAWMAP=str(work / "rawmap.dxbc"),
               DEADOS_SPLIT_CHANNELS=str(work / "splitChannels.dxbc"),
               DEADOS_WEIGHTED9=str(work / "weighted.bin"),
               DEADOS_WEIGHTED40=str(work / "weighted40.dxbc"),
               DEADOS_WEIGHTED41=str(work / "weighted.dxbc"),
               DEADOS_REORDER9=str(work / "reorder.bin"),
               DEADOS_REORDER40=str(work / "reorder40.dxbc"),
               DEADOS_REORDER41=str(work / "reorder.dxbc"),
               DEADOS_COMBINED=str(work / "combined.dxbc"), DEADOS_DUAL=str(work / "dual.bin"),
               DEADOS_COMPUTE_DIR=str(work.resolve()),
               DEADOS_PAIR=str(work / "pair.dxbc"), DEADOS_FIELDS=str(work / "fields.dxbc"))
    standard = work / "standard-tests.exe"
    subprocess.run(["rustc", "--test", "--edition", "2024", "-O", "--cfg", "mesh",
                    "--cfg", "window", "--cfg", 'feature="exports"', *externs,
                    "scripts/verify_triangle.rs", "-o", standard], cwd=ROOT, check=True)
    subprocess.run([standard, "d3dkmt::standard_provider"], cwd=ROOT, check=True)
    checks = work / "gen6-tests.exe"
    subprocess.run(["rustc", "--test", "--edition", "2024", "-O", "--cfg", "mesh",
                    "--cfg", "window", "--cfg", "word_shaders", "--cfg", 'feature="gen6-coverage"',
                    "--cfg", 'feature="exports"',
                    *externs, "scripts/verify_triangle.rs", "-o", checks], cwd=ROOT, env=env, check=True)
    subprocess.run([checks], cwd=ROOT, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reuse-build", action="store_true", help="Reuse a current scripts/build.py build")
    profiles = parser.add_mutually_exclusive_group()
    profiles.add_argument("--paired", action="store_true", help="Build and check a DevLink image with the standard runtime")
    profiles.add_argument("--virgl", action="store_true", help="Require VirGL D3D10/11 batches with the standard runtime")
    profiles.add_argument("--standard", action="store_true", help="Check ordinary WGL and D3D9 through D3D11 without lab services")
    profiles.add_argument("--compute", action="store_true", help="Compare D3D11 compute dispatches with WARP")
    profiles.add_argument("--textures", action="store_true", help="Check nearest and linear window sampling")
    profiles.add_argument("--apis", action="store_true", help="Check the DevLink renderers on a private reference runtime")
    parser.add_argument("--distro", default="Debian")
    args = parser.parse_args()
    if not args.reuse_build:
        subprocess.run([sys.executable, "-B", "scripts/build.py"], cwd=ROOT, check=True)
    out = verify_d3d11.OUT
    out.mkdir(parents=True, exist_ok=True)
    distro = ["wsl", "-d", args.distro, "--"]
    wsl = [*distro, "python3", "-B"]

    def relative(path):
        return path.relative_to(ROOT).as_posix()

    with tempfile.TemporaryDirectory(dir=out) as folder:
        work = Path(folder)
        tree = work / "tree"
        tree.mkdir()
        if args.apis or args.textures or args.compute or args.standard or args.virgl or args.paired:
            import lab_gpu
            profile = "compute" if args.compute else "textures" if args.textures else "apis"
            lab_gpu.build_compare(ROOT, "standard" if args.paired else profile)
            exe = tree / "api.exe"
            shutil.copyfile(ROOT / lab_gpu.BENCH_EXE, exe)
            print("API comparison", hashlib.sha256(exe.read_bytes()).hexdigest(), flush=True)
            if args.paired:
                verify_devlink.build()
                shutil.copyfile(verify_devlink.EXE, tree / "dc.exe")
                iso = work / "paired.iso"
                subprocess.run([*wsl, "scripts/image.py", ".", "--dev-lab", "--brief-vm",
                                "--fixture-tree", relative(tree),
                                "--output", relative(iso)], cwd=ROOT, check=True)
                subprocess.run([*wsl, "scripts/verify_compositor.py", relative(iso),
                                "--paired-compare"], cwd=ROOT, check=True)
                name = "DeadOS-Gen6-Standard-" + hashlib.sha256(iso.read_bytes()).hexdigest()[:12] + ".iso"
                target = out / name
                iso.rename(target)
                print("Private standard image", target)
                return
            if args.standard or args.virgl:
                iso = work / "standard.iso"
                subprocess.run([*wsl, "scripts/image.py", ".", "--brief-vm",
                                "--fixture-tree", relative(tree), "--output", relative(iso)],
                               cwd=ROOT, check=True)
                if args.virgl:
                    subprocess.run([*distro, "sh", "scripts/virgl.sh", "--compare", relative(iso), "--standard-compare"],
                                   cwd=ROOT, check=True)
                else:
                    subprocess.run([*wsl, "scripts/verify_compositor.py", relative(iso),
                                    "--standard-compare"], cwd=ROOT, check=True)
                return
            feature = "reference-coverage"
            dll, _ = runtime.compile_runtime("x64", out / feature / "runtime", features=(feature,))
            iso = work / "api.iso"
            subprocess.run([*wsl, "scripts/image.py", ".", "--dev-lab", "--brief-vm",
                            "--fixture-tree", relative(tree), "--d3d11-lab-runtime", relative(dll),
                            "--output", relative(iso)], cwd=ROOT, check=True)
            subprocess.run([*wsl, "scripts/verify_compositor.py", relative(iso),
                            "--compute-compare" if args.compute else
                            "--texture-compare" if args.textures else "--api-compare"],
                           cwd=ROOT, check=True)
            return
        # Build with the standalone probe name so the bytes and reference
        # key are the same in both runs. The image needs distinct paths.
        fb = verify_gl.compile_probe(tree, "framebuffer").rename(tree / "fbo.exe")
        fbo = expected(fb, verify_gl.OUT, "framebuffer")
        gl = expected(verify_gl.compile_probe(tree, "instances"), verify_gl.OUT, "instances")
        d3d = expected(verify_d3d11.compile_probe(tree), out, "windows")
        replay_shaders(work)
        verify_gl.compile_fixture(tree, "scripts/fixtures/gpu_suite.rs", "gpu.exe",
                                  dict(os.environ, FBO_EXPECTED=fbo, GL_EXPECTED=gl, D3D_EXPECTED=d3d))
        verify_devlink.build()
        shutil.copyfile(verify_devlink.EXE, tree / "dc.exe")
        dll, _ = runtime.compile_runtime("x64", out / "gen6-coverage/runtime", features=("gen6-coverage",))
        iso = work / "suite.iso"
        subprocess.run([*wsl, "scripts/image.py", ".", "--dev-lab", "--brief-vm",
                        "--fixture-tree", relative(tree), "--d3d11-lab-runtime", relative(dll),
                        "--output", relative(iso)], cwd=ROOT, check=True)
        capture = out / (work.name + "-suite.png")
        subprocess.run([*wsl, "scripts/verify_compositor.py", relative(iso), "--gpu-suite",
                        "--suite-capture", relative(capture)], cwd=ROOT, check=True)
        print("Suite dialog", capture)
        name = "DeadOS-Gen6-Graphics-" + hashlib.sha256(iso.read_bytes()).hexdigest()[:12] + ".iso"
        target = out / name
        # Windows rename fails if the destination exists. Keep existing ISOs intact.
        iso.rename(target)
        print("Private diagnostic image", target)


if __name__ == "__main__":
    main()
