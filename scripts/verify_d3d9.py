"""Compare the D3D1, D3D2, D3D3, D3D7, D3D8, D3D9, D3D9Ex and D3D12 probes on Windows and DeadOS."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile

import verify_compositor
from verify_d3d11 import ROOT, coverage_image, d3d9_blobs, d3d9_shaders, sdk_tools


OUT = ROOT / "target/d3d9"


def d3d12_shaders(work, compiler):
    for entry, profile in (
        ("CS_ROOT", "rootsig_1_0"), ("CS_BUFFER", "rootsig_1_0"), ("CS_TABLE", "rootsig_1_1"),
        ("raw_cs", "cs_5_0"), ("pair_cs", "cs_5_0"), ("float_cs", "cs_5_0"),
        ("DRAW_ROOT", "rootsig_1_0"), ("vs", "vs_5_0"), ("ps", "ps_5_0"), ("square", "ps_5_0"),
        ("CB_ROOT", "rootsig_1_0"), ("CB_TABLES", "rootsig_1_1"),
        ("cb_vs", "vs_5_0"), ("cb_tint", "ps_5_0"), ("cb_tail", "ps_5_0"),
        ("cb_mask", "ps_5_0"), ("cb_texture", "ps_5_0"),
        ("PULL_SHARED", "rootsig_1_0"), ("PULL_TABLES", "rootsig_1_1"),
        ("pull_vs", "vs_5_0"), ("pull_float", "ps_5_0"), ("pull_uint", "ps_5_0"),
        ("pull_sint", "ps_5_0"), ("pull_pixel", "ps_5_0"), ("pull_row", "ps_5_0"),
        ("WORD_ROOT", "rootsig_1_1"), ("WORD_TABLE", "rootsig_1_0"),
        ("raw_vs", "vs_5_0"), ("record_vs", "vs_5_0"), ("raw_ps", "ps_5_0"),
        ("record_ps", "ps_5_0"), ("raw_pair", "ps_5_0"), ("record_pixel", "ps_5_0"),
        ("raw_pixel", "ps_5_0"),
        ("STRIP_TABLE", "rootsig_1_1"), ("strip_first", "ps_5_0"),
        ("strip_second", "ps_5_0"), ("strip_both", "ps_5_0"), ("strip_alias", "ps_5_0"),
        ("strip_once", "ps_5_0"), ("strip_edges", "ps_5_0"), ("strip_edges_add", "ps_5_0"),
        ("strip_vs", "vs_5_0"), ("strip_point", "ps_5_0"), ("strip_linear", "ps_5_0"),
        ("strip_mix", "ps_5_0"), ("strip_info", "vs_5_0"), ("strip_color", "ps_5_0"),
        ("outputs_vs", "vs_5_0"), ("outputs_ps", "ps_5_0"), ("last_ps", "ps_5_0"),
        ("colors_ps", "ps_5_0"), ("product_ps", "ps_5_0"),
        ("TABLES", "rootsig_1_0"), ("STATIC_TABLE", "rootsig_1_1"),
        ("quad", "vs_5_0"), ("sampled", "ps_5_0"), ("pair", "ps_5_0"), ("mixed_pair", "ps_5_0"),
        ("tint_first", "ps_5_0"), ("tint_product", "ps_5_0"),
        ("loaded", "vs_5_0"), ("filtered", "ps_5_0"), ("modulate", "ps_5_0"),
    ):
        compute = profile == "cs_5_0" or entry.startswith("CS_")
        source = ROOT / "user/tests/modules" / ("d3d12_compute.hlsl" if compute else "d3d12_draw.hlsl")
        name = "draw_root" if entry == "DRAW_ROOT" else "draw_" + entry.lower()
        subprocess.run([compiler, "/nologo", "/T", profile, "/E", entry,
                        "/Fh", work / (name + ".h"), "/Vn", name, source], check=True)


def compile_probe(tree, arch, ex=False, include8=None, seven=False, twelve=False, three=False, two=False, one=False):
    vc, kit, sdk = sdk_tools()
    if ex:
        d3d9_blobs(tree.parent, kit / "bin" / sdk.name / "x64/fxc.exe")
    elif not (include8 or seven or twelve or three or two or one):
        d3d9_shaders(tree.parent, kit / "bin" / sdk.name / "x64/fxc.exe")
    source = "d3d8.cpp" if include8 else ("d3d9ex.cpp" if ex else "d3d9.cpp")
    exe = tree / ("d8.exe" if include8 else "d9.exe")
    if one:
        source, exe = "d3d1.cpp", tree / "d1.exe"
    if two:
        source, exe = "d3d2.cpp", tree / "d2.exe"
    if three:
        source, exe = "d3d3.cpp", tree / "d3.exe"
    if seven:
        source, exe = "d3d7.cpp", tree / "d7.exe"
    if twelve:
        d3d12_shaders(tree.parent, kit / "bin" / sdk.name / "x64/fxc.exe")
        source, exe = "d3d12.cpp", tree / "d12.exe"
    subprocess.run([
        vc / "bin/Hostx64" / arch / "cl.exe", "/nologo", "/O2", "/GS-", "/GR-", "/Zl", "/Oi", "/std:c++17",
        *("/I" + str(p) for p in (tree.parent, vc / "include", sdk / "shared", sdk / "um", sdk / "ucrt")),
        *(["/I" + str(include8.resolve())] if include8 else []),
        "/DDEADOS_GRAPHICS_SUITE", "/Fo" + str(tree.parent) + "/", "/Fe" + str(exe),
        "user/tests/modules/" + source, "user/tests/modules/d3d9_start.cpp",
        "/link", "/nodefaultlib", "/entry:start", "/subsystem:console",
        "/libpath:" + str(kit / "Lib" / sdk.name / "um" / arch),
        *(["dxgi.lib"] if twelve else ["gdi32.lib"] if include8 or seven or three or two or one else ["d3d9.lib"]),
        *(["dxguid.lib", "uuid.lib"] if seven or three or two or one else ["dxguid.lib"] if ex else []),
        "user32.lib", "kernel32.lib", "/Brepro",
    ], cwd=ROOT, check=True)
    return exe


def verify(arch, args):
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        work = Path(directory)
        tree = work / "tree"
        tree.mkdir()
        exe = compile_probe(tree, arch, args.ex, args.include8, args.seven, args.twelve, args.three, args.two, args.one)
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

        distro = ["wsl", "-d", args.distro, "--"]
        iso = work / "probe.iso"
        subprocess.run([*distro, "python3", "-B", "scripts/image.py", ".", "--fixture-tree", relative(tree),
                        *coverage_image(args.coverage), "--output", relative(iso)], cwd=ROOT, check=True)
        subprocess.run([*verify_compositor.verifier(distro, args.qemu, args.virgl), relative(iso),
                        f"--{exe.stem}-reference", relative(reference),
                        *(["--require-compute"] if args.require_compute else []),
                        *(["--coverage", args.coverage] if args.coverage else [])],
                       cwd=ROOT, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--distro", default="Debian")
    parser.add_argument("--arch", choices=("x86", "x64"))
    interface = parser.add_mutually_exclusive_group()
    interface.add_argument("--twelve", action="store_true", help="Run the D3D12 queue, resource, dispatch, draw and flip-chain probe")
    interface.add_argument("--one", action="store_true", help="Run DirectDraw and x86 Direct3D execute buffers")
    interface.add_argument("--two", action="store_true", help="Run DirectDraw 2 and the x86 Direct3D 2 HAL probe")
    interface.add_argument("--three", action="store_true", help="Run DirectDraw 4 and the x86 Direct3D 3 HAL probe")
    interface.add_argument("--seven", action="store_true", help="Run DirectDraw 7 and the x86 D3D7 HAL probe")
    interface.add_argument("--ex", action="store_true", help="Run the Direct3D 9Ex device and reset probe")
    interface.add_argument("--include8", type=Path, help="Run the x86 D3D8 probe with this d3d8.h include directory")
    parser.add_argument("--qemu", type=Path, help="Run the guest with a local QEMU executable outside WSL")
    parser.add_argument("--require-compute", action="store_true",
                        help="Require committed compute results from the VirGL2 device")
    parser.add_argument("--virgl", action="store_true", help="Require accelerated D3D1, 2, 3, 7, 8, 9, 9Ex or 12 device frames")
    parser.add_argument("--coverage", choices=("reference", "gen6"),
                        help="Check D3D12 compute reference tiles or Gen6 fallback on x64 VGA")
    parser.add_argument("--refresh", action="store_true", help="Replace cached Windows results after a driver change")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--reuse-build", action="store_true")
    mode.add_argument("--windows-only", action="store_true")
    args = parser.parse_args()
    if args.require_compute and not (args.virgl and args.twelve):
        parser.error("--require-compute requires --virgl --twelve")
    if args.coverage:
        if not args.twelve or args.arch == "x86" or args.virgl or args.windows_only:
            parser.error("--coverage requires an x64 --twelve guest run on standard VGA")
        args.arch = "x64"
    if args.include8:
        if args.arch == "x64" or not (args.include8 / "d3d8.h").is_file():
            parser.error("--include8 requires x86 and an include directory containing d3d8.h")
        args.arch = "x86"
    if args.virgl and (args.one or args.two or args.three or args.seven):
        if args.arch == "x64":
            parser.error("Direct3D 1, 2, 3 and 7 require x86")
        args.arch = "x86"
    if args.virgl and args.windows_only:
        parser.error("--virgl requires a guest run")
    OUT.mkdir(exist_ok=True, parents=True)
    if not args.reuse_build and not args.windows_only:
        subprocess.run([sys.executable, "-B", "scripts/build.py"], cwd=ROOT, check=True)
    for arch in ([args.arch] if args.arch else ["x64", "x86"]):
        verify(arch, args)


if __name__ == "__main__":
    main()
