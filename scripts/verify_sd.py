"""Exercise native SD hotplug on private, host-writable QEMU media."""
import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile

from verify_usb_write import (
    ROOT, click, desktop, digest, fixture, open_run, point_at, point_at_eject,
    select_drive,
)


def images(folder):
    sd = fixture(folder, "sd", b"Native SD\r\n")
    volume = fixture(folder, "sdhc", b"Replacement SDHC\r\n", hidden=2048)
    subprocess.run(["mcopy", "-i", str(volume), str(ROOT / "target/user/winver.exe"),
                    "::CARD.EXE"], check=True)
    hc = folder / "hc.raw"
    with hc.open("xb") as disk:
        disk.truncate(4 << 30)
    subprocess.run(["sfdisk", str(hc)], check=True, stdout=subprocess.DEVNULL,
                   input=b"label: dos\nstart=2048, size=131072, type=c\n")
    with hc.open("r+b") as disk, volume.open("rb") as source:
        disk.seek(2048 * 512)
        shutil.copyfileobj(source, disk)
    xc = folder / "xc.raw"
    with xc.open("xb") as disk:
        disk.truncate(64 << 30)
    subprocess.run(["mkfs.exfat", "-c", "128K", "-L", "SDXC", str(xc)], check=True)
    blank = folder / "blank.raw"
    with blank.open("xb") as disk:
        disk.truncate(64 << 20)
    return sd, hc, xc, blank


def exercise(folder, iso, kvm):
    sd, hc, xc, blank = images(folder)
    log = folder / "desktop.log"
    devices = ["-device", "sdhci-pci", "-drive", f"if=none,id=stick,file={sd},format=raw",
               "-device", "sd-card,drive=stick"]
    # Leave host writes enabled and choose the USB FAT32 write option.
    # Check mtimes even on sparse multi-GiB cards.
    def snapshot():
        return digest(sd), [p.stat().st_mtime_ns for p in (sd, hc, xc, blank)]

    def action(send, wait, edit):
        def replace(path, start):
            send("eject -f stick")
            removed = wait("SD storage removed", start)
            send(f"change stick {path} raw")
            return removed.end()

        wait("command=usb-fat32-write")
        wait("service=sdhci state=Started")
        first = wait("SD card sectors=131072 block_addressed=false")
        wait("service=sdstor state=Started", first.end())
        mounted = wait("disk D: format=Fat32 sectors=131072 mounted=true writable=false partition=false",
                       first.end())
        start = replace(hc, mounted.end())
        second = wait("SD card sectors=8388608 block_addressed=true", start)
        mounted = wait("disk D: format=Fat32 sectors=131072 mounted=true writable=false partition=true",
                       second.end(), 60)
        open_run(send, wait, mounted.end())
        keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot"}
        for c in r"d:\card.exe":
            send(f"sendkey {keys.get(c, c)} 60", 0.17)
        send("sendkey ret 80", 1)
        pid = wait(r"desktop PE role=4 pid=(\d+) ", mounted.end()).group(1)
        select_drive(send)
        send("screendump selected.ppm")
        click(send)
        busy = wait("SD eject letter=68 status=32", mounted.end())
        send("screendump busy.ppm")
        send("sendkey ret 80", 0.7)
        point_at(send, 448, 56)
        click(send)
        wait(f"desktop process exited pid={pid} status=0 mappings_retired=true", busy.end())
        point_at_eject(send)
        click(send)
        retired = wait("SD storage removed .*letters=0x1", busy.end())
        safe = wait("SD eject letter=68 status=0", retired.end())
        send("screendump safe.ppm")
        send("sendkey ret 80", 1)
        send("screendump after.ppm")
        if "SD card sectors=" in log.read_text(errors="replace")[safe.end():]:
            raise RuntimeError("Ejected card remounted without a physical change")
        send("eject -f stick", 1)
        send(f"change stick {xc} raw")
        third = wait("SD card sectors=134217728 block_addressed=true", safe.end())
        mounted = wait("disk D: format=Exfat sectors=134217728 mounted=true writable=false partition=false",
                       third.end(), 60)
        send("screendump xc.ppm", 0.5)
        start = replace(blank, mounted.end())
        unknown = wait("disk D: format=Unknown .*mounted=false writable=false", start)
        start = replace(sd, unknown.end())
        wait("disk D: format=Fat32 .*mounted=true writable=false partition=false", start, 60)

    before = snapshot()
    desktop(folder, iso.resolve(), kvm, True, devices, action, ehci=True)
    if snapshot() != before:
        raise RuntimeError("SD media modified")


def empty_slot(folder, iso, kvm):
    folder.mkdir()
    usb = fixture(folder, "usb", b"USB storage")
    sd = fixture(folder, "late", b"SD storage")
    devices = ["-device", "sdhci-pci,sd-spec-version=3", "-drive", "if=none,id=stick",
               "-device", "sd-card,drive=stick",
               "-drive", f"if=none,id=flash,file={usb},format=raw,readonly=on",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=flash"]

    def action(send, wait, edit):
        def tray(name, expected):
            send(f"screendump {name}.ppm", 0.4)
            bar = (folder / f"{name}.ppm").read_bytes()[-28 * 1024 * 3:]
            # Same USB indicator as verify_usb_write.exercise_tray.
            if bar.count(bytes([127, 255, 97]) * 3) != expected:
                raise RuntimeError(f"Incorrect USB tray count in {name}")

        wait("service=sdhci state=Started")
        flash = wait("disk D: format=Fat32 .*mounted=true writable=false")
        send(f"change stick {sd} raw")
        wait("SD card sectors=131072 block_addressed=false", flash.end())
        mounted = wait("disk E: format=Fat32 .*mounted=true writable=false", flash.end(), 60)
        send("sendkey esc 80", 1)
        tray("both", 1)
        send("device_del a", 1.5)
        removed = wait("USB storage removed .*letters=0x1", mounted.end())
        tray("only-sd", 0)
        send("eject -f stick")
        wait("SD storage removed .*letters=0x2", removed.end())

    desktop(folder, iso.resolve(), kvm, False, devices, action, ehci=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    parser.add_argument("--kvm", action="store_true")
    args = parser.parse_args()
    folder = Path(tempfile.mkdtemp(prefix="deados-sd-"))
    print(folder, flush=True)
    exercise(folder, args.iso, args.kvm)
    empty_slot(folder / "mixed", args.iso, args.kvm)
    print("Native SD, SDHC, SDXC, replacement, Eject and USB coexistence passed")
