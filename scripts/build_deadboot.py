"""Build the two firmware frontends and flatten the BIOS stage."""
import os
from pathlib import Path
import struct
import subprocess
import tempfile


def flatten(source):
    data = source.read_bytes()
    header = struct.unpack_from("<16sHHIQQQIHHHHHH", data)
    if (header[0][:7] != b"\x7fELF\x02\x01\x01" or header[1:5] != (2, 62, 1, 0x10000)
            or header[9:11] != (56, 1)):
        raise ValueError("Unexpected BIOS executable")
    kind, flags, offset, va, pa, size, memory, _ = struct.unpack_from("<IIQQQQQQ", data, header[5])
    if (kind != 1 or not flags & 1 or va != pa or pa != 0x10000
            or not 0 < size <= memory <= 61440 or offset + size > len(data)):
        raise ValueError("Unexpected BIOS segment")
    return data[offset:offset + size].ljust(61440, b"\0")


def build(root):
    cargo = ["cargo", "build", "--release", "--locked", "--offline", "-p", "deados-deadboot"]
    subprocess.run(cargo + ["--bin", "deadboot", "--target", "x86_64-unknown-uefi"],
                   cwd=root, check=True)
    env = dict(os.environ)
    env["RUSTFLAGS"] = ("-Crelocation-model=static -Ccode-model=small -Cno-redzone=yes "
                        "-Clink-arg=-Tboot/deadboot/bios/linker.ld")
    subprocess.run(cargo + ["--bin", "deadboot-bios", "--target", "x86_64-unknown-none"],
                   cwd=root, env=env, check=True)
    target = root / "target"
    stage = flatten(target / "x86_64-unknown-none/release/deadboot-bios")
    with tempfile.TemporaryDirectory(dir=target) as work:
        def assemble(name, size):
            output = Path(work) / (name + ".bin")
            subprocess.run(["nasm", "-f", "bin", "-o", str(output),
                            f"boot/deadboot/bios/{name}.asm"], cwd=root, check=True)
            data = output.read_bytes()
            if len(data) != size:
                raise ValueError(f"Bad {name} sector size")
            return data

        (target / "deadboot-bios.bin").write_bytes(assemble("start", 2048) + stage)
        (target / "deadboot-mbr.bin").write_bytes(assemble("mbr", 512))


if __name__ == "__main__":
    build(Path(__file__).resolve().parents[1])
