"""Boot the RISC-V checkpoint on QEMU virt with different harts, memory and disks,
and run native programs."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import random
import shutil
from struct import pack, pack_into
import subprocess
import tempfile
import time

import riscv_pe

ROOT = Path(__file__).resolve().parents[1]
KERNEL = ROOT / "target/riscv64imac-unknown-none-elf/release/deados-kernel"
SECTOR = 512
START = 2048  # First sector of the partition
RESERVED = 32
END = 0x0FFFFFFF

# What the DLLs in user/tests/modules export
NTDLL = ["DeadosDebugString", "DeadosProcessStart", "DeadosUnknownService", "NtTerminateProcess",
         "NtYieldExecution"]
LIBRARY = ["Weigh", "Mix", "Apply", "Name @9 NONAME", "Count", "Pause=ntdll.NtYieldExecution"]


def digest(data):
    """The checksum that the kernel and its test program compute."""
    value = 0
    for byte in data:
        value = (value * 31 + byte) % 2**64
    return value


def disk(path, files, mib=64):
    """Write an MBR disk with one FAT32 partition of 512-byte clusters."""
    total = mib * 2048 - START
    # Enough for one table entry per sector, so a little more than needed
    table = -(-(total + 2) * 4 // SECTOR)
    clusters = total - RESERVED - 2 * table
    fat = [0x0FFFFFF8, END] + [0] * clusters
    data = bytearray()

    def store(content):
        first = 2 + len(data) // SECTOR
        count = -(-len(content) // SECTOR)
        fat[first:first + count] = [*range(first + 1, first + count), END]
        data.extend(content.ljust(count * SECTOR, b"\0"))
        return first

    root = bytearray(SECTOR)
    store(root)
    date = (2026 - 1980) << 9 | 1 << 5 | 1
    for index, (name, content) in enumerate(files.items()):
        first = store(content) if content else 0
        stem, extension = name.split(".")
        pack_into("<8s3sBBBHHHHHHHI", root, 32 * index, stem.ljust(8).encode(),
                  extension.ljust(3).encode(), 0x20, 0, 0, 0, date, date, first >> 16, 0, date,
                  first & 0xFFFF, len(content))
    data[:SECTOR] = root
    used = len(data) // SECTOR

    boot = bytearray(SECTOR)
    pack_into("<3s8sHBHBHHBHHHII", boot, 0, b"\xeb\x58\x90", b"DEADOS", SECTOR, 1, RESERVED, 2, 0,
              0, 0xF8, 0, 63, 255, START, total)
    pack_into("<IHHIHH", boot, 36, table, 0, 0, 2, 1, 6)
    pack_into("<BBBI11s8s", boot, 64, 0x80, 0, 0x29, 1, b"NO NAME    ", b"FAT32   ")
    info = bytearray(SECTOR)
    info[:4] = b"RRaA"
    pack_into("<4sII", info, 484, b"rrAa", clusters - used, 2 + used)
    master = bytearray(SECTOR)
    pack_into("<B3sB3sII", master, 446, 0, b"\xfe\xff\xff", 12, b"\xfe\xff\xff", START, total)
    for sector in (boot, info, master):
        sector[510:] = b"\x55\xaa"

    with path.open("xb") as image:
        image.truncate(mib << 20)
        image.write(master)
        for copy in (0, 6):
            image.seek((START + copy) * SECTOR)
            image.write(boot + info)
        image.seek((START + RESERVED) * SECTOR)
        image.write(pack(f"<{len(fat)}I", *fat).ljust(table * SECTOR, b"\0") * 2 + data)


def programs(folder):
    """Build the test programs. The keys are names for the disk."""
    for name in ("ntdll", "library", "program"):
        riscv_pe.compile_rust(ROOT / f"user/tests/modules/riscv64_{name}.rs", folder / f"{name}.a")
    ntdll, library, program = (folder / name for name in ("ntdll.dll", "library.dll", "native.exe"))
    riscv_pe.link(ntdll, [folder / "ntdll.a"], library="ntdll.dll", exports=NTDLL)
    riscv_pe.link(library, [folder / "library.a"], library="library.dll", exports=LIBRARY,
                  providers={"ntdll.dll": NTDLL})
    riscv_pe.link(program, [folder / "program.a"], entry="start",
                  providers={"ntdll.dll": NTDLL, "library.dll": LIBRARY})
    good = program.read_bytes()

    def changed(old, new):
        assert good.count(old) == 1 and len(old) == len(new)
        return good.replace(old, new)

    return {
        "NTDLL.DLL": ntdll.read_bytes(), "LIBRARY.DLL": library.read_bytes(), "NATIVE.EXE": good,
        "X64.EXE": changed(b"PE\0\0\x64\x50", b"PE\0\0\x64\x86"),
        "NODLL.EXE": changed(b"library.dll", b"another.dll"),
        "NOEXPORT.EXE": changed(b"\0Weigh\0", b"\0Wight\0"),
        "SHORT.EXE": good[:-1],
    }


def boot(qemu, kernel, folder, name, arguments):
    """Return the console output up to the end of the checkpoint."""
    log = folder / f"{name}.log"
    command = [qemu, "-machine", "virt", "-display", "none", "-nodefaults", "-monitor", "none",
               "-serial", f"file:{log}", "-kernel", str(kernel), *arguments]
    text = ""
    with subprocess.Popen(command, cwd=folder) as vm:
        try:
            deadline = time.monotonic() + 100
            while time.monotonic() < deadline and vm.poll() is None:
                time.sleep(0.1)
                text = log.read_text(errors="replace") if log.exists() else ""
                if any(end in text for end in ("boot PASS", "boot refused", "panic", "x31=")):
                    time.sleep(0.2)  # The rest of the last line
                    break
        finally:
            vm.kill()
    return log.read_text(errors="replace") if log.exists() else text


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--qemu", default="qemu-system-riscv64")
    parser.add_argument("--kernel", type=Path, default=KERNEL)
    args = parser.parse_args()
    qemu = shutil.which(args.qemu)
    if qemu is None:
        parser.error(f"{args.qemu} not found")
    folder = Path(tempfile.mkdtemp(prefix="deados-riscv-"))
    print(folder, flush=True)

    large = random.Random(4).randbytes(700_001)
    disk(folder / "disk.raw", {"README.TXT": b"DeadOS\r\n", "LARGE.BIN": large, "EMPTY.TXT": b"",
                               **programs(folder)})
    (folder / "blank.raw").write_bytes(bytes(1 << 20))
    read = f'file="LARGE.BIN" bytes={len(large)} digest={digest(large):#x}'
    write = "remounted=2 removed=true"

    def storage(drive="snapshot=on", device=""):
        """The guests share the disk, and QEMU keeps what each one writes."""
        return ["-drive", f"if=none,id=disk,file={folder / 'disk.raw'},format=raw,{drive}",
                "-device", f"virtio-blk-pci,drive=disk{device}"]

    verify = ["-append", "verify-storage"]
    # Program and arguments: how it ends. The first and the last are the same,
    # so that nothing in between can have an effect that stays.
    success, illegal = "exited status=0x4d2\n", "exited status=0xc000001d\n"
    violation = "exited status=0xc0000005\n"
    runs = [
        ("NATIVE.EXE", success),
        ("NATIVE.EXE null", violation),
        ("NATIVE.EXE constant", violation),
        ("NATIVE.EXE data", violation),
        ("NATIVE.EXE kernel", violation),
        ("NATIVE.EXE illegal", illegal),
        ("NATIVE.EXE breakpoint", "exited status=0x80000003\n"),
        ("NONE.EXE", "not started: none.exe is missing\n"),
        ("X64.EXE", "not started: x64.exe is for Amd64\n"),
        ("NODLL.EXE", "not started: another.dll is missing\n"),
        ("NOEXPORT.EXE", "not started: modules: Pe(Unresolved)\n"),
        ("SHORT.EXE", "not started: short.exe: Image("),
        ("LIBRARY.DLL", "not started: library.dll: UnsupportedImage\n"),
        ("native.exe", success),
    ]
    ends = [f'program="{line}" {end}' for line, end in runs]
    # Both DLLs prefer the same address.
    ends.append('module="library.dll" base=0x180010000 preferred=0x180000000')

    def native(cpu, command="run=NATIVE.EXE"):
        return ["-cpu", cpu, "-append", command, *storage()]

    banks = [value for bank in range(2) for value in (
        "-object", f"memory-backend-ram,id=bank{bank},size=2G",
        "-numa", f"node,cpus={bank},memdev=bank{bank}")]
    others = ["-device", "qemu-xhci", "-device", "virtio-net-pci", "-device", "pcie-root-port",
              "-drive", f"if=none,id=blank,file={folder / 'blank.raw'},format=raw",
              "-device", "virtio-blk-pci,drive=blank"]
    # Name: harts, memory, arguments, expected output
    small = {
        "plain": (1, "256M", [], ["volume=none"]),
        "large-memory": (2, "4G", [], []),
        "firmware-timer": (2, "256M", ["-cpu", "rv64,sstc=false"], ["timer=sbi"]),
        "sv39-only": (1, "256M", ["-cpu", "rv64,sv57=false,sv48=false"], []),
        "no-sv39": (1, "256M", ["-cpu", "rv64,sv57=false,sv48=false,sv39=false"],
                    ["no Sv39 paging"]),
        "one-hart": (1, "256M", verify + storage(), [read, write]),
        "read-only-disk": (2, "256M", storage("readonly=on"),
                           [read, "writable=false"]),
        "modern-disk": (2, "256M", storage(device=",disable-legacy=on"),
                        ["volume=none"]),
        "other-devices": (2, "256M", others + verify + storage(),
                          ["unassigned=0 bridges=1", read, write]),
        "programs": (2, "256M", native("rv64,v=true,vlen=256",
                                       " ".join(f"run={line}" for line, _ in runs)),
                     ["vector_bytes=32", *ends]),
        "short-vectors": (1, "256M", native("rv64,v=true,vlen=128"),
                          ["vector_bytes=16", success]),
        "long-vectors": (1, "256M", native("rv64,v=true,vlen=512"),
                         ["vector_bytes=64", success]),
        # Programs need vectors, and the kernel has no room for such long ones.
        "too-long-vectors": (1, "256M", native("rv64,v=true,vlen=1024"),
                             ["vector_bytes=0", illegal]),
        "no-vectors": (1, "256M", native("rv64"), ["vector_bytes=0", illegal]),
        "no-volume": (1, "256M", ["-append", "run=NATIVE.EXE"], ["not started: no volume"]),
        # Far from the other one, because the host may not have memory for both.
        "two-banks": (2, "4G", banks, []),
    }
    # These need most of the host's processors.
    wide = {
        "four-harts": (4, "256M", verify + storage(), [read, write]),
        "eight-harts": (8, "256M", verify + storage(), [read, write]),
        "no-accessed-bits": (8, "256M", native("rv64,svadu=false,svade=true,v=true,vlen=256",
                                               "verify-storage run=NATIVE.EXE"),
                             [read, write, success]),
        "too-many-harts": (17, "256M", [], ["harts=16 listed=17"]),
    }

    def run(name, case):
        harts, memory, arguments, expected = case
        began = time.monotonic()
        text = boot(qemu, args.kernel.resolve(), folder, name,
                    ["-smp", str(harts), "-m", memory, *arguments])
        if name != "no-sv39":
            online = min(harts, 16)
            expected = [*expected, f"harts={online} at_once=", "early boot PASS"]
        missing = [value for value in expected if value not in text]
        print(f"{'FAIL' if missing else 'ok':4} {name} {time.monotonic() - began:.0f}s", *missing,
              sep="\n     missing: ", flush=True)
        return not missing

    with ThreadPoolExecutor(3) as pool:
        passed = list(pool.map(run, small, small.values()))
    passed += [run(name, case) for name, case in wide.items()]
    if not all(passed):
        raise SystemExit(f"{passed.count(False)} of {len(passed)} failed; logs are in {folder}")
    shutil.rmtree(folder)
    print(f"RISC-V boot, services, storage and programs passed in {len(passed)} configurations")


if __name__ == "__main__":
    main()
