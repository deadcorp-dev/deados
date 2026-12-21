"""Exercise the WASAPI microphone client using synthetic QEMU input only."""
import argparse
import math
import os
from pathlib import Path
import struct
import subprocess
import tempfile

from verify_hda import read_samples
from verify_usb_write import desktop, fixture, open_run, point_at


def synthetic_input(folder):
    # Private ALSA namespace. Neither direction has a host device.
    raw = folder / "test.raw"

    def sample(i, hz):
        return round(8000 * math.sin(2 * math.pi * hz * i / 48000))

    period = b"".join(struct.pack("<hh", sample(i, 600), sample(i, 1000)) for i in range(480))
    raw.write_bytes(period * 4000)
    config = folder / "alsa.conf"
    config.write_text('pcm.sink { type null }\n'
                      'pcm.source { type file slave.pcm "sink" file "/dev/null" '
                      f'infile "{raw}" format "raw" }}\n')
    os.environ["ALSA_CONFIG_PATH"] = str(config)
    return ["-audiodev", "alsa,id=io,in.dev=source,out.dev=sink,in.frequency=48000,in.channels=2,in.format=s16",
            "-device", "hda-micro,bus=sound.0,audiodev=io"]


def run(folder, iso, probe, kvm, absent, sleep=False):
    folder.mkdir()
    disk = fixture(folder, "input", b"Disposable WASAPI test")
    subprocess.run(["mcopy", "-i", disk, probe, "::MIC.EXE"], check=True)
    devices = ["-drive", f"if=none,id=stick,file={disk},format=raw",
               "-device", "usb-storage,id=a,bus=hc.0,port=3,drive=stick",
               "-device", "intel-hda,id=sound"]
    log = folder / "desktop.log"
    if absent:
        devices += ["-audiodev", "none,id=io", "-device", "hda-output,bus=sound.0,audiodev=io"]
    else:
        devices += synthetic_input(folder)

    def action(send, wait, edit):
        wait("disk D: format=Fat32 sectors=131072 mounted=true writable=true", timeout=4)
        for mode in ("n" if absent else "xs" if sleep else "xr"):
            start = len(log.read_text(errors="replace"))
            open_run(send, wait, start)
            keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot", " ": "spc"}
            for c in r"d:\mic.exe " + mode:
                send(f"sendkey {keys.get(c, c)} 60")
            send("sendkey ret 80", 0.4)
            pid = wait(r"desktop PE role=4 pid=(\d+) ", start).group(1)
            if mode == "r":
                send("screendump recording.ppm", 0.3)
                point_at(send, 944, 752)
                send("mouse_button 2")
                send("mouse_button 0", 0.35)
                send("screendump recording-menu.ppm", 0.2)
                send("sendkey esc 80")
            if mode == "s":
                send("system_powerdown", 0.55)
                send("sendkey down 70")
                send("sendkey down 70")
                send("sendkey ret 70")
                wait("entering S0 idle", start)
                send("sendkey x 80", 1.5)
                send("system_powerdown")
                wait("resumed S0 idle", start)
            result = wait(rf"desktop process exited pid={pid} status=(\S+) mappings_retired=true", start, 30)
            if result.group(1) != "0":
                raise RuntimeError(f"capture mode {mode} failed at check {result.group(1)}")
            if mode == "r":
                send("screendump stopped.ppm", 0.3)
            print(f"Capture probe {mode} passed", flush=True)

    try:
        desktop(folder, iso, kvm, True, devices, action, ehci=True)
    finally:
        if log.exists():
            for line in log.read_text(errors="replace").splitlines():
                if "HDA" in line or "panic" in line:
                    print(line)
    if absent:
        return
    wav = folder / "mic.wav"
    subprocess.run(["mcopy", "-i", disk, "::MIC.WAV", wav], check=True)
    samples = read_samples(wav)
    if len(samples) != 240000:
        raise RuntimeError("expected 2.5 seconds of captured stereo")
    for ch, hz in enumerate((600, 1000)):
        values = samples[ch::2]
        for offset in range(4800, 120000, 4800):
            block = values[offset:offset+4800]
            actual = 10 * sum(a <= 0 < b for a, b in zip(block, block[1:]))
            if max(block) < 100 or min(block) > -100 or abs(actual - hz) > 20:
                raise RuntimeError(f"channel {ch} frame {offset} peak {max(block)} frequency {actual}")
    print("Verified 600/1000 Hz stereo across the two-second DMA wrap")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    parser.add_argument("probe", type=Path)
    parser.add_argument("--kvm", action="store_true")
    parser.add_argument("--sleep", action="store_true", help="suspend while capturing")
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="deados-capture-"))
    print(root, flush=True)
    for absent in (False, True):
        run(root / ("absent" if absent else "capture"), args.iso.resolve(), args.probe.resolve(), args.kvm, absent, args.sleep)
