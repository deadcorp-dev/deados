"""DeadBoot package and boot media. Input files are staged by image.py."""
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile


def package(boot, modules, output, command, timeout):
    def pad():
        stream.write(bytes(-stream.tell() % 4096))

    def append(source):
        start = stream.tell()
        with source.open("rb") as f:
            shutil.copyfileobj(f, stream)
        size = stream.tell() - start
        if not 0 < size < 2**32:
            raise ValueError(f"Bad boot file size for {source}")
        pad()
        return size

    with output.open("xb") as stream:
        stream.write(bytes(4096))
        kernel = append(boot / "deados-kernel")
        for filename, label in modules:
            name = label.encode("utf-8")
            if not 0 < len(name) <= 4088 or b"\0" in name:
                raise ValueError("Invalid module label")
            source = boot / filename
            size = source.stat().st_size
            stream.write(struct.pack("<II", size, len(name)))
            stream.write(name)
            pad()
            if append(source) != size:
                raise ValueError(f"Changed while packaging {source}")
        size = stream.tell()
        command = command.encode("ascii")
        if (len(command) > 512 or b"\0" in command or not 0 <= timeout <= 60
                or size >= 2**32 or not 1 <= len(modules) <= 8192):
            raise ValueError("DeadBoot package limit exceeded")
        stream.seek(0)
        stream.write(struct.pack("<8sIIII", b"DBPK0001", size, kernel, len(modules), timeout))
        stream.write(command + b"\0")


def populate(fat, archive, loader, bits=32, hidden=0):
    """Align the first file after the root to a CD sector for BIOS."""
    cluster = 1 if bits == 32 else 4
    subprocess.run(["mkfs.fat", "-F", str(bits), "-s", str(cluster), "-S", "512",
                    "-h", str(hidden), "-n", "DEADOS", str(fat)], check=True)
    with fat.open("rb") as f:
        bpb = f.read(512)
    reserved, = struct.unpack_from("<H", bpb, 14)
    if bits == 32:
        fat_size, = struct.unpack_from("<I", bpb, 36)
        if struct.unpack_from("<I", bpb, 44)[0] != 2:
            raise ValueError("Unexpected FAT32 root")
    else:
        fat_size, = struct.unpack_from("<H", bpb, 22)
        entries, = struct.unpack_from("<H", bpb, 17)
        root_sectors = (entries * 32 + 511) // 512
    data = reserved + bpb[16] * fat_size
    if bits == 16:
        data += root_sectors
    sector = data + (1 if bits == 32 else 0)
    pad = -sector % 4
    if bpb[13] != cluster or pad % cluster:
        raise ValueError("Unexpected FAT geometry")
    copy = ["mcopy", "-i", str(fat)]
    if pad:
        filler = fat.with_name("align.bin")
        filler.write_bytes(bytes(pad * 512))
        subprocess.run(copy + [str(filler), "::ALIGN.BIN"], check=True)
    subprocess.run(copy + [str(archive), "::DEADOS.BIN"], check=True)
    subprocess.run(["mmd", "-i", str(fat), "::EFI", "::EFI/BOOT"], check=True)
    subprocess.run(copy + [str(loader), "::EFI/BOOT/BOOTX64.EFI"], check=True)
    offset = (sector + pad) * 512
    with fat.open("rb") as image, archive.open("rb") as package_file:
        image.seek(offset)
        while chunk := package_file.read(1 << 20):
            if image.read(len(chunk)) != chunk:
                raise ValueError("BIOS needs contiguous DEADOS.BIN")
    return offset // 2048, (data, reserved, fat_size, cluster)


def hybrid(iso, mbr, fat_size, offset, size):
    """Resolve the two El Torito entries, then expose the ESP to USB firmware."""
    def read_at(pos, n):
        f.seek(pos)
        return f.read(n)

    with iso.open("r+b") as f:
        record = read_at(17 * 2048, 2048)
        if record[:7] != b"\0CD001\1":
            raise ValueError("Missing El Torito boot record")
        catalog = read_at(struct.unpack_from("<I", record, 71)[0] * 2048, 128)
        if (catalog[32:34] != b"\x88\0" or catalog[64:66] != b"\x91\xef"
                or catalog[96:98] != b"\x88\0"):
            raise ValueError("Expected BIOS and UEFI catalog entries")
        bios, = struct.unpack_from("<I", catalog, 40)
        esp, = struct.unpack_from("<I", catalog, 104)
        if (read_at(bios * 2048 + 64, 8) != b"DBBIOS01"
                or read_at((esp + offset) * 2048, 8) != b"DBPK0001"
                or len(mbr) != 512 or mbr[510:] != b"\x55\xaa"):
            raise ValueError("Unexpected boot sector layout")
        f.seek(bios * 2048 + 72)
        f.write(struct.pack("<III", bios, esp + offset, size))
        struct.pack_into("<Q", mbr, 424, bios * 4)
        struct.pack_into("<B3sB3sII", mbr, 446, 0x80, b"\xfe\xff\xff", 0xef,
                         b"\xfe\xff\xff", esp * 4, fat_size // 512)
        f.seek(0)
        f.write(mbr)


def installer(work, image, modules, loader, bios, mbr):
    """Two quick-format layouts sharing one standalone DeadBoot package."""
    archive = work / "installed.bin"
    # Setup stamps the placeholder only when it also creates a DOSFS volume.
    command = "verbose-boot dosfs=0000000000000000"
    if ("wifi.key", "wifi-profile-key") in modules:
        command += " iwl6300-wifi"
    package(image / "boot", modules, archive, command, 0)
    size = archive.stat().st_size
    start = 2048
    sectors = 64 * 2048
    prefix = bytearray(start * 512)
    stage = bios.read_bytes()
    if stage[64:72] != b"DBBIOS01" or len(stage) > len(prefix) - 2048 or len(mbr) != 512:
        raise ValueError("Unexpected DeadBoot stages")
    prefix[:512] = mbr
    prefix[2048:2048 + len(stage)] = stage
    struct.pack_into("<Q", prefix, 424, 4)
    parts = []
    for bits, kind in [(32, 0xef), (16, 0x0e)]:
        fat = work / f"system{bits}.img"
        with fat.open("xb") as f:
            f.truncate(sectors * 512)
        offset, geometry = populate(fat, archive, loader, bits, start)
        subprocess.run(["mcopy", "-s", "-i", str(fat), str(image / "licenses"), "::"], check=True)
        struct.pack_into("<III", prefix, 2048 + 72, 1, start // 4 + offset, size)
        struct.pack_into("<B3sB3sII", prefix, 446, 0x80, b"\xfe\xff\xff", kind,
                         b"\xfe\xff\xff", start, sectors)
        with fat.open("rb") as f:
            parts.append(prefix + f.read(offset * 2048))
            f.seek(size, 1)
            # Keep even all-zero file tails through the last allocated cluster.
            pos = f.tell()
            data, reserved, length, cluster = geometry
            f.seek(reserved * 512)
            table = f.read(length * 512)
            width = bits // 8
            clusters = (len(table.rstrip(b"\0")) + width - 1) // width - 2
            end = (data + clusters * cluster) * 512
            if not pos < end <= sectors * 512:
                raise ValueError("Unexpected final FAT extent")
            f.seek(pos)
            parts.append(f.read(end - pos))
    with (image / "boot/install.bin").open("xb") as out:
        out.write(struct.pack("<8s5I484x", b"DBINST01", size, *map(len, parts)))
        with archive.open("rb") as src:
            shutil.copyfileobj(src, out)
        for part in parts:
            out.write(part)


def build(root, image, modules, output, command, timeout, *, install=False):
    target = root / "target"
    loader = target / "x86_64-unknown-uefi/release/deadboot.efi"
    bios = target / "deadboot-bios.bin"
    mbr = bytearray((target / "deadboot-mbr.bin").read_bytes())
    with tempfile.TemporaryDirectory(prefix="deadboot-", dir=output.parent) as work:
        work = Path(work)
        archive = work / "DEADOS.BIN"
        if install:
            installer(work, image, modules, loader, bios, mbr)
            modules = [*modules, ("install.bin", "install-media")]
        package(image / "boot", modules, archive, command, timeout)
        fat = work / "efi.img"
        mib = (archive.stat().st_size + loader.stat().st_size) // (1 << 20)
        with fat.open("xb") as f:
            f.truncate(max(64, mib + mib // 32 + 4) << 20)
        offset, _ = populate(fat, archive, loader)
        iso = work / "image.iso"
        subprocess.run(["xorriso", "-as", "mkisofs", "-R", "-J", "-V", "DEADOS",
                        "-o", str(iso), "-b", "boot/bios.bin", "-no-emul-boot",
                        "-boot-load-size", "4", "-eltorito-alt-boot",
                        "-e", "boot/efi.img", "-no-emul-boot", "-graft-points",
                        f"boot/bios.bin={bios}", f"boot/efi.img={fat}",
                        f"licenses={image/'licenses'}"], check=True)
        hybrid(iso, mbr, fat.stat().st_size, offset, archive.stat().st_size)
        iso.replace(output)
