"""Boot an isolated HD Audio verification ISO under QEMU and measure its PCM."""
import argparse
import array
from pathlib import Path
import subprocess
import sys
import tempfile
import struct
import wave

ROOT = Path(__file__).resolve().parents[1]


def read_samples(path):
    # QEMU can leave both length fields zero when the guest exits. Retain
    # the original capture. Supply only those lengths in a separate WAV.
    raw = bytearray(path.read_bytes())
    if (raw[:8] == b"RIFF" + bytes(4) and raw[8:16] == b"WAVEfmt "
            and raw[36:44] == b"data" + bytes(4) and len(raw) % 4 == 0):
        struct.pack_into("<I", raw, 4, len(raw) - 8)
        struct.pack_into("<I", raw, 40, len(raw) - 44)
        path = path.with_suffix(".sized.wav")
        path.write_bytes(raw)
    with wave.open(str(path), "rb") as wav:
        if (wav.getframerate(), wav.getnchannels(), wav.getsampwidth()) != (48000, 2, 2):
            raise RuntimeError("expected 48 kHz stereo S16")
        samples = array.array("h", wav.readframes(wav.getnframes()))
    if sys.byteorder != "little":
        samples.byteswap()
    return samples


def measure(path):
    samples = read_samples(path)
    left = samples[::2]
    if left != samples[1::2]:
        raise RuntimeError("stereo channels disagree")
    # Ignore partial blocks at start, stop and the transition. Require at
    # least two consecutive 50 ms windows per tone in the expected order.
    found = []
    for pos in range(0, len(left) - 2399, 2400):
        block = left[pos:pos + 2400]
        if max(block) < 20 or min(block) > -20:
            found.append(0)
            continue
        crossings = sum(a <= 0 < b for a, b in zip(block, block[1:]))
        found.append(crossings * 20)
    cursor = 0
    for target in [440, 880]:
        for i in range(cursor, len(found) - 1):
            if all(abs(hz - target) <= 20 for hz in found[i:i + 2]):
                cursor = i + 2
                break
        else:
            raise RuntimeError(f"missing {target} Hz tone in {found}")
    print(f"{path.name}: {len(left)} frames, 50 ms estimates in Hz {found}")


def measure_render(path):
    """Check a QEMU WAV from audio_services.exe p, including new PCM after wrap."""
    samples = read_samples(path)
    pairs = []
    for pos in range(0, len(samples) - 4799, 4800):
        pair = []
        for channel in (0, 1):
            block = samples[pos + channel:pos + 4800:2]
            hz = 20 * sum(a <= 0 < b for a, b in zip(block, block[1:]))
            pair.append(hz if min(block) < -20 and max(block) > 20 else 0)
        pairs.append(tuple(pair))
    cursor = 0
    for target, windows in [((600, 1000), 18), ((1000, 600), 23)]:
        streak = 0
        while cursor < len(pairs) and streak < windows:
            matches = all(abs(a - b) <= 20 for a, b in zip(pairs[cursor], target))
            streak = streak + 1 if matches else 0
            cursor += 1
        if streak < windows:
            raise RuntimeError(f"missing stereo sequence {target} in {pairs}")
    print(f"{path.name}: {len(samples) // 2} frames, 50 ms stereo estimates in Hz {pairs}")


def check_menu(folder, iso, kvm):
    from verify_usb_write import desktop, point_at

    wav = folder / "test.wav"
    devices = ["-device", "intel-hda,id=sound",
               "-audiodev", f"wav,id=sink,path={wav},out.frequency=48000",
               "-device", "hda-output,bus=sound.0,audiodev=sink"]

    def action(send, wait, edit):
        wait("HDA Virtual .*48000 Hz stereo S16")
        point_at(send, 944, 752)

        def menu():
            send("mouse_button 2")
            send("mouse_button 0", 0.6)

        def test(name):
            menu()
            send("sendkey end 80")
            send(f"screendump {name}.ppm", 0.4)
            send("sendkey ret 80", 1.3)

        test("full")
        menu()
        send("sendkey home 80")
        send("sendkey down 80")
        send("sendkey ret 80", 0.4)
        test("quarter")
        menu()
        send("sendkey home 80")
        send("sendkey ret 80", 0.4)
        menu()
        send("screendump muted.ppm", 0.4)
        send("sendkey esc 80")

    desktop(folder, iso, kvm, False, devices, action, ehci=True)
    measure_menu(wav, (1, 4))
    print("Taskbar stereo test passed at 100% and 25%")


def measure_menu(wav, divisors):
    samples = read_samples(wav)
    # Check consecutive 50 ms windows away from tone boundaries. QEMU may
    # omit idle time between the two independent DMA runs.
    # The virtual codec attenuates PCM after the driver's volume scaling.
    # Measure the actual ratio at the sink, allowing for S16 rounding.
    peak = max(samples, default=0)
    if not 100 <= peak <= 2048:
        raise RuntimeError(f"Unexpected stereo test peak {peak}")
    cursor = 0
    for divisor in divisors:
        level = peak // divisor
        for channel, frequency in enumerate((440, 880)):
            count = 0
            while cursor + 4800 <= len(samples) and count < 3:
                block = samples[cursor:cursor + 4800]
                cursor += 4800
                active = block[channel::2]
                hz = 20 * sum(a <= 0 < b for a, b in zip(active, active[1:]))
                match = (not any(block[1-channel::2]) and abs(hz - frequency) <= 20
                         and abs(max(active) - level) <= 3 and abs(min(active) + level) <= 3)
                count = count + 1 if match else 0
            if count < 3:
                raise RuntimeError(f"Missing channel {channel}, {frequency} Hz at peak {level}")


def run(folder, iso, model, codec):
    name = f"{model}-{codec or 'absent'}"
    log = folder / (name + ".log")
    wav = folder / (name + ".wav")
    command = [
        "qemu-system-x86_64", "-machine", "pc", "-cpu", "max", "-smp", "2",
        "-m", "512M", "-vga", "std", "-boot", "order=d", "-nic", "none",
        "-display", "none", "-monitor", "none", "-no-reboot", "-cdrom", str(iso),
        "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04", "-serial", f"file:{log}",
        "-device", f"{model},id=sound",
    ]
    if codec:
        command += ["-audiodev", f"wav,id=sink,path={wav},out.frequency=48000",
                    "-device", f"{codec},bus=sound.0,audiodev=sink"]
    result = subprocess.run(command, timeout=60)
    data = log.read_text(errors="replace")
    if not codec:
        if (result.returncode != 35 or "HDA start failed no codec" not in data
                or "HDA verification unavailable" not in data or "panic" in data):
            raise RuntimeError(data[-1200:])
        print("Missing codec rejected")
        return
    if result.returncode != 33 or "HDA verification passed, DMA stopped" not in data:
        raise RuntimeError(data[-1200:])
    measure(wav)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--desktop", type=Path, help="test the speaker menu on a normal boot ISO")
    parser.add_argument("--kvm", action="store_true", help="accelerate the desktop check")
    parser.add_argument("--render", type=Path, nargs="+",
                        help="Measure QEMU captures from audio_services.exe p or r")
    args = parser.parse_args()
    if args.render:
        for path in args.render:
            measure_render(path)
        sys.exit(0)
    folder = Path(tempfile.mkdtemp(prefix="hda-", dir=ROOT / "target"))
    print(folder, flush=True)
    if args.desktop:
        check_menu(folder, args.desktop.resolve(), args.kvm)
        sys.exit(0)
    iso = folder / "verification.iso"
    subprocess.run([sys.executable, str(ROOT / "scripts/image.py"), str(ROOT),
                    "--output", str(iso), "--verify-hda"], check=True)
    run(folder, iso, "intel-hda", "hda-output")
    run(folder, iso, "ich9-intel-hda", "hda-duplex")
    run(folder, iso, "intel-hda", None)
