"""Build freestanding PE runtime providers and their real export forwarders."""
from pathlib import Path
import json
from datetime import datetime, timezone
import os
import shutil
import struct
import subprocess

ROOT = Path(__file__).resolve().parents[1]
TARGET = "x86_64-pc-windows-msvc"


def build():
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    host = next(line.split(": ", 1)[1] for line in subprocess.check_output(["rustc", "-Vv"], text=True).splitlines() if line.startswith("host: "))
    linker = sysroot / "lib/rustlib" / host / "bin" / ("rust-lld.exe" if os.name == "nt" else "rust-lld")
    target = ROOT / "target/runtime-build"
    environment = dict(os.environ)
    environment.pop("CARGO_ENCODED_RUSTFLAGS", None)
    # Capture real build provenance. SOURCE_DATE_EPOCH permits reproducible release builds.
    epoch = environment.get("SOURCE_DATE_EPOCH")
    date = (datetime.fromtimestamp(int(epoch), timezone.utc) if epoch else datetime.now(timezone.utc)).strftime("%Y%m%d")
    revision = subprocess.check_output(["git", "rev-parse", "--short=8", "HEAD"], cwd=ROOT, text=True).strip()
    dirty = subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT, text=True).strip()
    version = next(line.split('"')[1] for line in (ROOT / "user/runtime/Cargo.toml").read_text().splitlines() if line.startswith('version ='))
    environment["DEADOS_RELEASE_ID"] = f"{date}-{version}-release-g{revision}" + ("-dirty" if dirty else "")
    environment["RUSTFLAGS"] = " ".join([
        "-Clinker=" + str(linker), "-Clink-arg=/noentry", "-Clink-arg=/nodefaultlib",
        "-Clink-arg=/subsystem:windows", "-Clink-arg=/base:0x180000000", "-Clink-arg=/Brepro",
    ])
    subprocess.run([
        "cargo", "build", "--release", "--locked", "--offline", "--target", TARGET,
        "--manifest-path", str(ROOT / "user/runtime/Cargo.toml"), "--target-dir", str(target),
    ], cwd=ROOT, env=environment, check=True)
    output = ROOT / "target/user"
    output.mkdir(exist_ok=True)
    shutil.copyfile(target / TARGET / "release/deados_runtime.dll", output / "deados_runtime.dll")
    exports = json.loads((ROOT / "user/runtime/exports.json").read_text(encoding="utf-8"))
    definitions = target / "definitions"
    definitions.mkdir(exist_ok=True)
    # lld produces only an import library for a .def with no object input.
    # This authored COFF data section gives a forwarder-only DLL its image
    # input without inventing code or a DLL initialization callback.
    marker = b"DeadOS runtime export provider\0"
    metadata = definitions / "provider.obj"
    metadata.write_bytes(
        struct.pack("<HHIIIHH", 0x8664, 1, 0, 0, 0, 0, 0)
        + struct.pack("<8sIIIIIIHHI", b".rdata\0\0", 0, 0, len(marker), 60, 0, 0, 0, 0, 0x40000040)
        + marker
    )
    for index, (library, names) in enumerate(exports.items(), start=1):
        if library == 'msvcrt.dll':
            from crt_runtime import build as build_crt
            build_crt(ROOT,linker,output,0x180000000+index*0x1000000)
            continue
        resources = []
        if library == 'shell32.dll':
            from resources import build as build_resources
            resources.append(str(build_resources(ROOT/'user/resources/shell32.rc',definitions/'shell32-resources.obj')))
        definition = definitions / (library + ".def")
        definition.write_text("LIBRARY " + library + "\nEXPORTS\n" + "".join(
            "    " + name + "=deados_runtime." + name
            + (" @61" if library == 'shell32.dll' and name == 'RunFileDlg' else "")
            + "\n" for name in names
        ), encoding="utf-8")
        subprocess.run([
            str(linker), "-flavor", "link", "/dll", "/noentry", "/nodefaultlib", "/machine:x64",
            "/subsystem:windows", "/Brepro", "/base:" + hex(0x180000000 + index * 0x1000000),
            "/def:" + str(definition), "/out:" + str(output / library),
            str(metadata), *resources,
        ], cwd=ROOT, check=True)
        if not (output / library).is_file():
            raise RuntimeError("Provider DLL was not produced: " + library)
    return ["deados_runtime.dll", *exports]


if __name__ == "__main__":
    print(json.dumps({"providers": build()}))
