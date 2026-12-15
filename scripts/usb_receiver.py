"""Synthetic USB HID receiver for verify_xhci.py, using QEMU usb-redir.

Local socket only. See usbredir usb-redirection-protocol.txt v0.7.
No host USB device is opened or passed through.
"""
import re
import select
import subprocess
import socket
from struct import Struct, pack, unpack
import time


# Full-speed device. The extra HID interface and keyboard OUT endpoint
# must be configured but must never receive a transfer.
DEVICE = bytes.fromhex("12 01 00 02 00 00 00 40 fe ca 01 00 00 01 00 00 00 01")
# (boot protocol, IN endpoint, packet size, optional OUT endpoint)
INTERFACES = [(0, 0x85, 16, None), (2, 0x82, 4, None), (1, 0x81, 8, 1)]


# Three buttons and two axes plus a constant byte, deliberately no wheel.
MOUSE_REPORT = bytes.fromhex(
    "05 01 09 02 a1 01 09 01 a1 00 05 09 19 01 29 03 15 00 25 01 "
    "95 03 75 01 81 02 95 01 75 05 81 01 05 01 09 30 09 31 15 81 "
    "25 7f 75 08 95 02 81 06 95 01 81 01 c0 c0"
)


def interval(protocol):
    # Poll the full-speed mouse every millisecond.
    return 1 if protocol == 2 else 10


# One numbered pointer report with five buttons, two relative 16-bit
# axes and a signed wheel. Both motion fields exceed the boot format.
WIDE_REPORT = bytes.fromhex(
    "05 01 09 02 a1 01 85 07 09 01 a1 00 05 09 19 01 29 05 15 00 25 01 "
    "75 01 95 05 81 02 75 03 95 01 81 01 05 01 09 30 09 31 16 01 80 "
    "26 ff 7f 75 10 95 02 81 06 09 38 15 81 25 7f 75 08 95 01 81 06 c0 c0"
)


def configuration(interfaces, report):
    body = bytearray()
    for i, (protocol, ep, size, out) in enumerate(interfaces):
        body.extend([9, 4, i, 0, 2 if out else 1, 3, int(bool(protocol)), protocol, 0])
        body.extend([9, 0x21, 0x11, 1, 0, 1, 0x22, len(report) if protocol == 2 else 32, 0])
        body.extend([7, 5, ep, 3, size, 0, interval(protocol)])
        if out:
            body.extend([7, 5, out, 3, size, 0, interval(protocol)])
    return bytes([9, 2, 9 + len(body), 0, len(interfaces), 1, 0, 128, 50]) + body


class Redir:
    def __init__(self, stream):
        self.stream = stream
        self.header = Struct("<III")

    def send(self, kind, data=b"", ident=0):
        self.stream.sendall(self.header.pack(kind, len(data), ident) + data)

    def read(self, length):
        data = bytearray()
        while len(data) < length:
            chunk = self.stream.recv(length - len(data))
            if not chunk:
                raise RuntimeError("usb-redir disconnected")
            data.extend(chunk)
        return data


class Receiver(Redir):
    def __init__(self, stream, probe):
        super().__init__(stream)
        self.probe = probe
        self.descriptor = WIDE_REPORT if probe == "wide" else MOUSE_REPORT
        self.interfaces = list(INTERFACES)
        if probe == "wide":
            self.interfaces[1] = (2, 0x82, 8, None)
        self.report_protocol = False
        self.config = 0
        self.configurations = 0
        self.mouse_probes = 0
        self.protocols = set()
        self.receiving = set()
        self.sequence = 0

    def describe(self):
        types = bytearray([255] * 32)
        intervals = bytearray(32)
        owners = bytearray(32)
        sizes = [0] * 32
        for i in [0, 16]:
            types[i], sizes[i] = 0, 64
        numbers, classes, subclasses, protocols = [bytearray(32) for _ in range(4)]
        for i, (protocol, ep, size, out) in enumerate(self.interfaces):
            numbers[i], classes[i], subclasses[i], protocols[i] = i, 3, int(bool(protocol)), protocol
            for addr in [ep, out] if out else [ep]:
                e = (addr & 15) + (16 if addr & 128 else 0)
                types[e], intervals[e], owners[e], sizes[e] = 3, interval(protocol), i, size
        self.send(5, types + intervals + owners + pack("<32H", *sizes))
        self.send(4, pack("<I", len(self.interfaces)) + numbers + classes + subclasses + protocols)

    def service(self):
        kind, length, ident = self.header.unpack(self.read(self.header.size))
        data = self.read(length)
        if kind == 0:  # hello, device version + packet sizes + 64-bit IDs + 32-bit bulk lengths
            self.send(0, pack("<64sI", b"DeadOS HID test", 0x72))
            self.header = Struct("<IIQ")
            self.describe()
            self.send(1, bytes([1, 0, 0, 0]) + DEVICE[8:14])
        elif kind == 3:  # reset
            self.config = 0
            self.report_protocol = False
            self.protocols.clear()
            self.receiving.clear()
        elif kind in (6, 7):  # set/get configuration
            if kind == 6:
                self.configurations += 1
                self.config = data[0]
                self.report_protocol = False
                self.protocols.clear()
                self.receiving.clear()
                self.describe()
            self.send(8, bytes([0, self.config]), ident)
        elif kind in (15, 16):  # start/stop interrupt reception
            if kind == 15:
                self.receiving.add(data[0])
            else:
                self.receiving.discard(data[0])
            self.send(17, bytes([0, data[0]]), ident)
        elif kind == 100:  # USB control transfer
            ep, req, rt, _, value, index, size = unpack("<BBBBHHH", data[:10])
            response = b""
            status = 0
            if (rt, req, value) == (128, 6, 0x100):
                response = DEVICE[:size]
            elif (rt, req, value) == (128, 6, 0x200):
                response = configuration(self.interfaces, self.descriptor)[:size]
            elif (rt, req, value, index) == (0x81, 6, 0x2200, 1) and self.config == 1:
                self.mouse_probes += 1
                if self.probe == "stall":
                    status = 4
                elif self.probe == "short":
                    response = MOUSE_REPORT[:size - 2]
                else:
                    response = self.descriptor[:size]
            elif ((rt, req, value, size, index) == (0x21, 11, 1, 0, 1)
                  and self.config == 1 and self.probe == "wide"):
                self.report_protocol = True
                self.protocols.add(index)
            elif (rt, req, value, size) == (0x21, 11, 0, 0) and index in (1, 2) and self.config == 1:
                if index == 1:
                    self.report_protocol = False
                self.protocols.add(index)
            else:
                status = 4  # STALL
            self.send(100, pack("<BBBBHHH", ep, req, rt, status, value, index, len(response))
                      + response, ident)
        elif kind != 21:  # cancellation has no reply
            raise RuntimeError(f"Unexpected usb-redir message {kind}")

    def report(self, ep, data):
        if ep not in self.receiving:
            raise RuntimeError(f"Inactive endpoint {ep:#x}")
        self.send(103, pack("<BBH", ep, 0, len(data)) + bytes(data), self.sequence)
        self.sequence += 1


def exercise(vm, stream, log, standby, probe):
    receiver = Receiver(stream, probe)

    def serve(delay, marker=None):
        deadline = time.monotonic() + delay
        while time.monotonic() < deadline:
            if marker:
                text = log.read_text(errors="replace") if log.exists() else ""
                if marker in text:
                    return
                if vm.poll() is not None or any(m in text for m in ("panic", "xHCI start failed", "input refused")):
                    break
            if select.select([stream], [], [], 0.05)[0]:
                receiver.service()
        if marker:
            raise RuntimeError(f"Missing {marker!r} in {log}")

    serve(120, "compositor present pid=")
    serve(1)
    if standby:
        # The receiver already owns the mouse. Claim its keyboard
        # only when the preferred direct keyboard goes away.
        if receiver.protocols != {1} or receiver.receiving != {0x82}:
            raise RuntimeError("Standby keyboard activated before disconnect")
        before = receiver.configurations
        vm.stdin.write(b"device_del primary\n")
        vm.stdin.flush()
        serve(10, "USB HID Keyboard stopped")
        serve(1)
        if receiver.configurations != before:
            raise RuntimeError("Reconfigured the active mouse during keyboard takeover")
    wide = probe == "wide"
    wheel = "true" if wide else "false"
    if (receiver.mouse_probes != 1 or receiver.report_protocol != wide
            or f"USB mouse wheel={wheel}" not in log.read_text(errors="replace")):
        raise RuntimeError(f"Incorrect mouse protocol or wheel detection for {probe}")
    if receiver.protocols != {1, 2} or receiver.receiving != {0x81, 0x82}:
        raise RuntimeError(f"Unexpected active interfaces {receiver.protocols}, endpoints {receiver.receiving}")
    receiver.report(0x81, [8, 0, 21, 0, 0, 0, 0, 0])  # Win+R
    serve(0.1)
    receiver.report(0x81, [0] * 8)
    serve(15, "desktop PE role=1 ")
    pid = re.search(r"desktop PE role=1 pid=(\d+) ", log.read_text(errors="replace")).group(1)
    serve(1)
    # From (512,384) to the Run dialog's Cancel button at (203,698).
    # The fourth vendor byte must never contribute motion or a wheel detent.
    if wide:
        receiver.report(0x82, pack("<BBhhb", 7, 0, -155, 157, 0))
        serve(0.15)
        receiver.report(0x82, pack("<BBhhb", 7, 0, 1, 0, 0))
    elif standby:
        # Deliver ten reports at a time. Six counts is still 1:1, even
        # when the desktop receives several completions in a single poll.
        for _ in range(5):
            for _ in range(10):
                receiver.report(0x82, [0, 250, 6, 42])
            serve(0.15)
        for dx, dy in [(-5, 6), (-5, 6), (1, 2)]:
            receiver.report(0x82, [0, dx & 255, dy, 42])
    else:
        # Three accelerated reports and a fine adjustment.
        for _ in range(3):
            receiver.report(0x82, [0, 205, 52, 42])
            serve(0.15)
        receiver.report(0x82, [0, 253, 2, 42])
    serve(0.15)
    shot = log.stem
    vm.stdin.write(f"screendump {shot}.ppm\n".encode())
    vm.stdin.flush()
    serve(0.3)
    for buttons in [1, 0]:
        receiver.report(0x82, pack("<BBhhb", 7, buttons, 0, 0, 0) if wide else [buttons, 0, 0])
        serve(0.2)
    serve(15, f"desktop process exited pid={pid} status=0 mappings_retired=true")
    if wide:
        from verify_xhci import check_wheel

        def press(key, mods=0):
            receiver.report(0x81, [mods, 0, key, 0, 0, 0, 0, 0])
            serve(0.08)
            receiver.report(0x81, [0] * 8)
            serve(0.08)

        def screenshot(name):
            vm.stdin.write(f"screendump {name}.ppm\n".encode())
            vm.stdin.flush()
            serve(0.5)

        def scroll(delta):
            receiver.report(0x82, pack("<BBhhb", 7, 0, 0, 0, delta))
            serve(0.6)

        press(21, 8)  # Win+R
        serve(1)
        keys = {" ": 44, ":": 51, "\\": 49, ".": 55}
        for c in r"notepad.exe c:\wheel.txt":
            press(keys.get(c, ord(c) - ord("a") + 4), 2 if c == ":" else 0)
        press(40)
        serve(2)
        check_wheel(log.parent, "wide-wheel", screenshot, scroll)

        # A wrong ID invalidates only this mouse stream. The keyboard
        # on the same slot must still be able to close Notepad.
        after_cancel = log.read_text(errors="replace").partition(f"desktop process exited pid={pid} ")[2]
        editor = re.search(r"desktop PE role=4 pid=(\d+) ", after_cancel)
        if editor is None:
            raise RuntimeError("Notepad did not start")
        receiver.report(0x82, pack("<BBhhb", 8, 1, 0, 0, 0))
        serve(10, "USB HID Mouse stopped")
        press(0x3d, 4)  # Alt+F4
        serve(10, f"desktop process exited pid={editor.group(1)} status=0 mappings_retired=true")
    receiver.send(2)
    serve(10, "USB HID Keyboard stopped")
    serve(10, "USB HID Mouse stopped")
    if log.read_text(errors="replace").count("USB HID Keyboard stopped") != 1 + int(standby):
        raise RuntimeError("Missing receiver keyboard loss")
    if log.read_text(errors="replace").count("USB HID Mouse stopped") != 1:
        raise RuntimeError("Missing or repeated receiver mouse loss")
    mode = "standby keyboard" if standby else "both channels"
    print(f"Composite HID ({mode}, {probe}): Win+R, Cancel and both channel disconnects passed", flush=True)


def run_receiver(folder, command, log, standby=False, probe="padding"):
    path = log.with_suffix(".sock")
    with socket.socket(socket.AF_UNIX) as listener:
        listener.bind(str(path))
        listener.listen(1)
        listener.settimeout(10)
        command += ["-device", "qemu-xhci,id=hc"]
        if standby:
            command += ["-device", "usb-kbd,id=primary,bus=hc.0,port=1"]
        command += [
            "-chardev", f"socket,id=redir,path={path.name}",
            "-device", "usb-redir,chardev=redir,bus=hc.0,port=2",
        ]
        with subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
            try:
                with listener.accept()[0] as stream:
                    stream.settimeout(5)
                    exercise(vm, stream, log, standby, probe)
            except Exception:
                if log.exists():
                    for line in log.read_text(errors="replace").splitlines():
                        if any(s in line for s in ("USB", "xHCI", "input ready", "desktop PE", "panic")):
                            print(line, flush=True)
                raise
            finally:
                vm.terminate()
                try:
                    vm.wait(5)
                except subprocess.TimeoutExpired:
                    vm.kill()
