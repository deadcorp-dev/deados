"""Synthetic UVC 1.0 camera on a private QEMU usb-redir socket."""
import argparse
from pathlib import Path
import select
import socket
from struct import Struct, pack, unpack
import subprocess
import tempfile
import time

from usb_receiver import Redir
from verify_usb_write import click, fixture, guest, point_at

DEVICE = bytes.fromhex("12010002ef020140f20430b2899902010301")
CONFIG = bytes.fromhex((Path(__file__).resolve().parents[1] /
                        "kernel/src/drivers/uvc/chicony.hex").read_text())


class Camera(Redir):
    def __init__(self, stream):
        super().__init__(stream)
        self.alt = self.config = self.sequence = self.frames = 0
        self.streaming = False
        self.probe = None
        self.committed = False
        self.started = 0
        self.reject = False

    def describe(self):
        types = bytearray([255] * 32)
        intervals = bytearray(32)
        owners = bytearray(32)
        sizes = [0] * 32
        for i in [0, 16]:
            types[i], sizes[i] = 0, 64
        types[19], sizes[19], intervals[19] = 3, 16, 6
        if self.alt:
            types[17], sizes[17], intervals[17], owners[17] = 1, 800, 1, 1
        self.send(5, types + intervals + owners + pack("<32H", *sizes))
        self.send(4, pack("<I", 2) + b"".join(pack("<BB30x", *p)
                  for p in [(0, 1), (14, 14), (1, 2), (0, 0)]))

    def control(self, data, ident):
        ep, req, rt, _, value, index, size = unpack("<BBBBHHH", data[:10])
        setup = (rt, req, value, index, size)
        result = b""
        if setup[:3] == (128, 6, 0x100):
            result = DEVICE[:size]
        elif setup[:3] == (128, 6, 0x200):
            result = CONFIG[:size]
        elif setup == (0x21, 1, 0x100, 1, 26):
            assert self.config == 1 and not self.alt
            assert data[10:] == pack("<HBBI18x", 1, 1, 4, 666666)
            self.probe = data[10:28] + pack("<II", 153600, 800)
        elif setup == (0xa1, 0x81, 0x100, 1, 26):
            assert self.probe
            result = self.probe if not self.reject else self.probe[:22] + pack("<I", 3073)
        elif setup == (0x21, 1, 0x200, 1, 26):
            assert self.probe == data[10:]
            self.committed = True
        else:
            raise RuntimeError(f"Unknown control {setup}")
        self.send(100, pack("<BBBBHHH", ep, req, rt, 0, value, index, len(result)) + result, ident)

    def service(self):
        kind, length, ident = self.header.unpack(self.read(self.header.size))
        data = self.read(length)
        if kind == 0:
            self.send(0, pack("<64sI", b"DeadOS camera test", 0x72))
            self.header = Struct("<IIQ")
            self.describe()
            self.send(1, bytes([2, 239, 2, 1]) + DEVICE[8:14])
        elif kind == 3:
            self.config = self.alt = 0
            self.streaming = False
        elif kind in (6, 7):
            if kind == 6:
                self.config = data[0]
                self.alt = 0
                self.committed = self.streaming = False
                self.describe()
            self.send(8, bytes([0, self.config]), ident)
        elif kind in (9, 10):
            if kind == 9:
                assert data[0] == 1 and data[1] in (0, 3)
                self.alt = data[1]
                assert not self.alt or self.committed
                self.streaming = False
                self.describe()
            self.send(11, bytes([0, data[0], self.alt]), ident)
        elif kind in (12, 13):
            assert data[0] == 0x81
            self.streaming = kind == 12
            if self.streaming:
                assert self.alt == 3
                self.started += 1
                self.next = time.monotonic()
            self.send(14, bytes([0, 0x81]), ident)
        elif kind == 100:
            self.control(data, ident)
        elif kind != 21:
            raise RuntimeError(f"Unexpected usb-redir message {kind}")

    def video(self):
        # Four saturated bars with a moving black band on white.
        yuy2 = b"".join(bytes([y, u, y, v]) * 40 for y, u, v in
                        [(81, 90, 240), (145, 54, 34), (41, 240, 110), (235, 128, 128)])
        black = bytes([16, 128, 16, 128]) * 160
        offset = self.frames * 10 % 220
        image = yuy2 * offset + black * 20 + yuy2 * (220 - offset)
        batch = bytearray()
        for i in range(200):
            flags = 0x80 | (self.frames & 1) | (2 if i == 199 else 0)
            payload = bytes([2, flags]) + image[768*i:768*(i+1)]
            batch += self.header.pack(102, len(payload) + 4, self.sequence)
            batch += pack("<BBH", 0x81, 0, len(payload)) + payload
            self.sequence += 1
        self.stream.sendall(batch)
        self.frames += 1
        self.next = time.monotonic() + 0.045


def picture(path):
    header, size, maximum, data = path.read_bytes().split(b"\n", 3)
    assert (header, size, maximum) == (b"P6", b"1024 768", b"255")
    # Sample outside the cursor. Every row must be either the moving
    # black band or the four BT.601 color bars.
    def pixel(x, y):
        at = 3 * ((265 + y) * 1024 + 352 + x)
        return data[at:at + 3]

    rows = [tuple(pixel(x, y) for x in (40, 120, 200, 280)) for y in range(240)]
    black = (bytes(3),) * 4
    bars = (bytes([255, 0, 0]), bytes([0, 255, 1]), bytes([0, 0, 255]), bytes([255] * 3))
    assert rows.count(black) == 20 and rows.count(bars) == 220, set(rows)
    return rows


def exercise(folder, iso):
    log = folder / "guest.log"
    disk = fixture(folder, "photos", b"Disposable camera test")
    cmd = guest(iso, log, True, True) + [
        "-device", "usb-ehci,id=hc", "-device", "usb-kbd,bus=hc.0,port=1",
        "-device", "usb-mouse,bus=hc.0,port=2",
        "-drive", f"if=none,id=stick,file={disk},format=raw",
        "-device", "usb-storage,bus=hc.0,port=3,drive=stick",
        "-chardev", "socket,id=redir,path=camera.sock",
        "-device", "usb-redir,chardev=redir,bus=hc.0,port=4"]
    with socket.socket(socket.AF_UNIX) as listener:
        listener.bind(str(folder / "camera.sock"))
        listener.listen(1)
        listener.settimeout(10)
        with subprocess.Popen(cmd, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
            try:
                with listener.accept()[0] as stream:
                    stream.settimeout(5)
                    peer = Camera(stream)

                    def serve(seconds):
                        until = time.monotonic() + seconds
                        while time.monotonic() < until:
                            if peer.streaming and time.monotonic() >= peer.next:
                                peer.video()
                            if select.select([stream], [], [], 0.005)[0]:
                                peer.service()

                    def send(c, delay=0.25):
                        vm.stdin.write((c + "\n").encode())
                        vm.stdin.flush()
                        serve(delay)

                    def key(name, delay=0.32):
                        send(f"sendkey {name} 75", delay)

                    def shot(name):
                        send(f"screendump {name}.ppm", 0.3)

                    serve(2.5)
                    key("w")
                    for _ in range(120):
                        if log.exists() and "compositor present" in log.read_text(errors="replace"):
                            break
                        serve(0.5)
                    serve(1)
                    for k in ["ctrl-esc", "p", "a", "m"]:
                        key(k)
                    shot("ready")
                    assert not peer.started
                    key("ret", 1.2)
                    shot("live")
                    serve(0.5)
                    shot("next")
                    assert peer.started == 1 and peer.streaming
                    assert picture(folder / "live.ppm") != picture(folder / "next.ppm")
                    key("tab")
                    key("ret", 0.8)
                    shot("save")
                    assert not peer.streaming and not peer.alt and not peer.config
                    key("esc")
                    shot("cancel")
                    point_at(send, 488, 528)
                    click(send)
                    key("ctrl-a")
                    for k in ["d", "shift-semicolon", "backslash", "p", "i", "c", "dot", "b", "m", "p"]:
                        key(k, 0.18)
                    shot("path")
                    key("ret", 1.4)
                    shot("saved")
                    point_at(send, 392, 528)
                    click(send)
                    shot("again")
                    assert peer.started == 2 and peer.streaming
                    send("system_powerdown", 0.8)
                    key("down")
                    key("down")
                    key("ret", 0.8)
                    assert "entering S0 idle" in log.read_text(errors="replace")
                    assert not peer.streaming and not peer.alt
                    send("system_powerdown", 1.2)
                    shot("awake")
                    assert peer.started == 2
                    peer.reject = True
                    click(send)
                    shot("rejected")
                    assert peer.started == 2 and not peer.config
                    peer.reject = False
                    click(send)
                    assert peer.started == 3 and peer.streaming
                    key("esc", 0.6)
                    shot("closed")
                    assert not peer.streaming and not peer.alt
                    for k in ["ctrl-esc", "p", "a", "m", "ret"]:
                        key(k)
                    serve(0.7)
                    assert peer.started == 4 and peer.streaming
                    peer.streaming = False
                    peer.send(2)
                    serve(1)
                    shot("removed")
                    key("ret")
                    shot("unavailable")
                    key("esc")
                    text = log.read_text(errors="replace")
                    assert "EHCI detached" in text and "unsupported UVC probe" in text
                    assert "panic" not in text and "EHCI hotplug stopped" not in text
                    assert "resumed S0 idle" in text
                    print(f"{peer.started} starts, sleep, rejected mode, close and removal passed")
            finally:
                if vm.poll() is None:
                    vm.kill()
    bmp = folder / "pic.bmp"
    subprocess.run(["mcopy", "-i", disk, "::PIC.BMP", bmp], check=True)
    data = bmp.read_bytes()
    assert len(data) == 230454 and data[:2] == b"BM"
    assert unpack("<IiiHH", data[14:30]) == (40, 320, 240, 1, 24)
    rows = picture(folder / "saved.ppm")
    for y, row in enumerate(rows):
        for x, rgb in zip((40, 120, 200, 280), row):
            at = 54 + 3 * ((239 - y) * 320 + x)
            assert data[at:at + 3] == rgb[::-1]
    print("Saved bitmap matches the frozen preview")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    folder = Path(tempfile.mkdtemp(prefix="deados-camera-"))
    print(folder, flush=True)
    exercise(folder, parser.parse_args().iso.resolve())
