"""Exercise EHCI CDC Ethernet against a local USB redirection peer."""
import argparse
from collections import deque
from pathlib import Path
import select
import socket
from struct import Struct, pack, unpack
import subprocess
import tempfile
import time

from usb_receiver import Redir
from verify_deadboot import shutdown_desktop
from verify_ehci import devices
from verify_xhci import guest, storage_fixture

# High-speed AX88179A descriptors. No physical NIC, MAC or host network needed.
DEVICE = bytes.fromhex("12 01 10 02 00 00 00 40 95 0b 90 17 00 02 01 02 03 03")
CONFIGS = [
    bytes.fromhex("09 02 2e 00 01 01 00 a0 32 09 04 00 00 04 ff ff 00 04 "
                  "07 05 81 03 10 00 0b 07 05 82 02 00 02 00 07 05 03 02 00 02 00 07 05 05 02 00 02 00"),
    bytes.fromhex("09 02 56 00 02 02 00 a0 32 09 04 00 00 01 02 0d 00 00 05 24 00 10 01 "
                  "05 24 06 00 01 0d 24 0f 05 00 00 00 00 ea 05 00 00 00 06 24 1a 00 01 2b "
                  "07 05 81 03 10 00 0b 09 04 01 00 00 0a 00 01 00 09 04 01 01 02 0a 00 01 00 "
                  "07 05 82 02 00 02 00 07 05 03 02 00 02 00"),
    bytes.fromhex("09 02 50 00 02 03 00 a0 32 09 04 00 00 01 02 06 00 00 05 24 00 10 01 "
                  "05 24 06 00 01 0d 24 0f 05 00 00 00 00 ea 05 00 00 00 07 05 81 03 10 00 0b "
                  "09 04 01 00 00 0a 00 00 00 09 04 01 01 02 0a 00 00 00 "
                  "07 05 82 02 00 02 00 07 05 03 02 00 02 00"),
]
MAC = bytes.fromhex("025400123456")
PEER = bytes.fromhex("025400000001")
IP = bytes([10, 42, 0, 10])
GW = bytes([10, 42, 0, 1])


def checksum(packet):
    words = unpack(f"!{len(packet) // 2}H", packet)
    total = sum(words)
    while total >> 16:
        total = (total & 65535) + (total >> 16)
    return pack("!H", total ^ 65535)


def ipv4(protocol, payload):
    header = pack("!BBHHHBBH", 69, 0, 20 + len(payload), 1, 0, 64, protocol, 0) + GW + IP
    return MAC + PEER + b"\x08\x00" + header[:10] + checksum(header) + header[12:] + payload


def echo(kind, body):
    head = bytes([kind, 0])
    return ipv4(1, head + checksum(head + b"\0\0" + body) + body)


class Adapter(Redir):
    def __init__(self, stream):
        super().__init__(stream)
        self.reset()
        self.delimiters = 0

    def reset(self):
        self.config = self.alt = 0
        self.filtered = self.interrupt = self.delimiter = False
        self.packets = deque()
        self.pending = deque()

    def describe(self):
        types = bytearray([255] * 32)
        sizes = [0] * 32
        owners = bytearray(32)
        intervals = bytearray(32)
        for i in (0, 16):
            types[i], sizes[i] = 0, 64
        types[17], sizes[17], intervals[17] = 3, 16, 11
        if self.alt:
            for i in (18, 3):
                types[i], sizes[i], owners[i] = 2, 512, 1
        self.send(5, types + intervals + owners + pack("<32H", *sizes))
        self.send(4, pack("<I", 2) + b"".join(pack("<BB30x", a, b) for a, b in
                  [(0, 1), (2, 10), (6, 0), (0, 0)]))

    def attach(self):
        self.reset()
        self.describe()
        self.send(1, bytes([2, 0, 0, 0]) + DEVICE[8:14])

    def control(self, data, ident):
        ep, req, rt, _, value, index, size = unpack("<BBBBHHH", data[:10])
        setup = rt, req, value, index
        if setup == (128, 6, 256, 0):
            result = DEVICE
        elif rt == 128 and req == 6 and 512 <= value <= 514:
            result = CONFIGS[value - 512]
        elif setup == (128, 6, 768, 0):
            result = bytes([4, 3, 9, 4])
        elif setup == (128, 6, 773, 1033):
            result = bytes([26, 3]) + MAC.hex().upper().encode("utf-16le")
        elif setup == (33, 67, 12, 0) and self.alt == 1 and size == 0:
            self.filtered = True
            result = b""
        else:
            raise RuntimeError(f"Unexpected control {setup}")
        result = result[:size]
        self.send(100, pack("<BBBBHHH", ep, req, rt, 0, value, index, len(result)) + result, ident)

    def link(self, up):
        if not self.interrupt or not self.filtered:
            raise RuntimeError("Missing interrupt endpoint or packet filter")
        self.send(103, pack("<BBH", 129, 0, 8) + bytes([161, 0, int(up), 0, 0, 0, 0, 0]))

    def outbound(self, frame):
        if self.delimiter:
            if frame:
                raise RuntimeError("Missing zero-length delimiter")
            self.delimiter = False
            self.delimiters += 1
            return
        if frame[6:12] != MAC:
            raise RuntimeError("Wrong USB source MAC")
        if frame[12:14] == b"\x08\x06":
            if frame[38:42] == GW:
                self.packets.append(MAC + PEER + frame[12:20] + b"\x00\x02" + PEER + GW + MAC + IP)
        elif frame[23] == 17 and frame[34:38] == pack("!HH", 68, 67):
            dhcp = bytearray(300)
            dhcp[:3] = bytes([2, 1, 6])
            dhcp[4:8] = frame[46:50]
            dhcp[16:20], dhcp[28:34] = IP, MAC
            kind = {1: 2, 3: 5}[frame[284]]
            dhcp[236:268] = (bytes([99, 130, 83, 99, 53, 1, kind, 54, 4]) + GW
                             + bytes([1, 4, 255, 255, 255, 0, 3, 4]) + GW
                             + bytes([51, 4, 0, 0, 0, 120, 255]))
            self.packets.append(ipv4(17, pack("!HHHH", 67, 68, 308, 0) + dhcp))
        elif frame[23] == 1 and frame[34] == 8:
            self.packets.append(echo(0, frame[38:50]))
        elif frame[23] == 1 and frame[34] == 0 and frame[38:] == bytes(474):
            self.delimiter = True
        else:
            raise RuntimeError(f"Unexpected frame {frame[:42].hex()}")

    def deliver(self):
        while self.pending and self.packets:
            ident = self.pending.popleft()
            packet = self.packets.popleft()
            self.send(101, pack("<BBHIH", 130, 0, len(packet), 0, 0) + packet, ident)

    def service(self):
        kind, length, ident = self.header.unpack(self.read(self.header.size))
        data = self.read(length)
        if kind == 0:
            self.send(0, pack("<64sI", b"DeadOS ECM test", 0x72))
            self.header = Struct("<IIQ")
            self.attach()
        elif kind == 3:
            self.reset()
        elif kind in (6, 7):
            if kind == 6:
                if data != b"\x03":
                    raise RuntimeError(f"Wrong configuration {data}")
                self.config = 3
                self.describe()
            self.send(8, bytes([0, self.config]), ident)
        elif kind == 9 and data == bytes([1, 1]) and self.config == 3:
            self.alt = 1
            self.describe()
            self.send(11, bytes([0, 1, 1]), ident)
        elif kind in (15, 16) and data[0] == 129:
            self.interrupt = kind == 15
            self.send(17, bytes([0, 129]), ident)
            if self.interrupt:
                self.link(True)
        elif kind == 100:
            self.control(data, ident)
        elif kind == 101 and self.filtered:
            ep, _, size, stream, high = unpack("<BBHIH", data[:10])
            if stream or high:
                raise RuntimeError("Unexpected bulk stream")
            if ep == 130 and size == 2048:
                self.pending.append(ident)
            elif ep == 3 and size == len(data) - 10:
                self.outbound(data[10:])
                self.send(101, pack("<BBHIH", ep, 0, size, 0, 0), ident)
            else:
                raise RuntimeError(f"Bulk endpoint {ep} length {size}")
            self.deliver()
        elif kind == 21:
            if ident in self.pending:
                # A schedule switch can cancel outstanding INs. Return
                # usb_redir_cancelled before the same ID is used again.
                self.pending.remove(ident)
                self.send(101, pack("<BBHIH", 130, 1, 0, 0, 0), ident)
        else:
            raise RuntimeError(f"Unexpected usb-redir message {kind} {data[:10].hex()}")


def exercise(vm, adapter, log, screenshots):
    def serve(ready, timeout=30):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline and vm.poll() is None:
            data = log.read_text(errors="replace") if log.exists() else ""
            if "panic" in data or "EHCI hotplug stopped" in data:
                raise RuntimeError("Kernel or controller fault")
            if ready(data):
                return
            if select.select([adapter.stream], [], [], 0.05)[0]:
                adapter.service()
        raise RuntimeError("Guest timed out")

    def wait(marker, count=1, timeout=30):
        print(f"Waiting for {marker} ({count})", flush=True)
        serve(lambda data: data.count(marker) >= count, timeout)

    def send(command, delay=0.15):
        vm.stdin.write((command + "\n").encode())
        vm.stdin.flush()
        if command == "sendkey ret 80":
            return  # The shutdown dialog can immediately power off the VM.
        until = time.monotonic() + delay
        serve(lambda _: time.monotonic() >= until)

    send("set_link onboard off")
    wait("compositor present pid=", timeout=90)
    wait("Intel 82574L MAC")
    wait("network started=2")
    wait("disk D: format=Fat16 sectors=14336 mounted=true writable=false")
    wait("USB ECM MAC 02:54:00:12:34:56")
    wait("USB ECM link=up")
    wait("DHCP bound address=10.42.0.10")
    wait("gateway echo=Reachable")
    # Wrap the receive queue and force a 512-byte response, including ZLP.
    adapter.packets.extend([bytes(60)] * 10 + [echo(8, bytes(474))])
    adapter.deliver()
    serve(lambda _: adapter.delimiters == 1, 8)
    print("Passed ECM MAC, DHCP, ARP, ICMP and 512-byte echo delimiter", flush=True)
    if screenshots:
        send("sendkey meta_l-r 85", 1)
        wait("desktop PE role=1 pid=")
        for command in ["cmd", "ipconfig /all", "cls", "netdiag"]:
            for char in command:
                key = {" ": "spc", "/": "slash"}.get(char, char)
                send(f"sendkey {key} 60")
            send("sendkey ret 65", 1)
            if command in ("ipconfig /all", "netdiag"):
                send(f"screendump {screenshots / (command.split()[0] + '.ppm')}", 0.5)
        send("sendkey alt-f4 80", 0.5)
    adapter.link(False)
    wait("USB ECM link=down")
    wait("DHCP address withdrawn")
    adapter.link(True)
    wait("gateway echo=Reachable", 2)
    adapter.send(2)
    wait("EHCI detached mask=")
    wait("USB ECM removed")
    adapter.attach()
    wait("USB ECM MAC 02:54:00:12:34:56", 2)
    wait("gateway echo=Reachable", 3)
    print("Passed cable recovery, USB unplug and fresh lease on reattach", flush=True)
    shutdown_desktop(send)
    vm.wait(20)
    text = log.read_text(errors="replace")
    if ("EHCI halted, bus mastering disabled" not in text or "shutdown processes retired" not in text
            or "panic" in text or "stopped after I/O error" in text):
        raise RuntimeError("Unexpected device fault or incomplete shutdown")
    print("Passed desktop shutdown with active USB Ethernet, input and storage", flush=True)


def run(iso, kvm, screenshots):
    with tempfile.TemporaryDirectory(prefix="deados-ecm-") as work, socket.socket(socket.AF_UNIX) as listener:
        folder = Path(work)
        log = folder / "serial.log"
        listener.bind(str(folder / "usb.sock"))
        listener.listen(1)
        listener.settimeout(10)
        disk = folder / "storage.raw"
        storage_fixture(disk)
        command = guest(iso, log, kvm, desktop=True) + devices(disk) + [
            "-netdev", "hubport,id=isolated,hubid=0",
            "-device", "e1000e,id=onboard,netdev=isolated",
            "-chardev", "socket,id=redir,path=usb.sock",
            "-device", "usb-redir,chardev=redir,bus=hc.0,port=3",
        ]
        with subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
            try:
                with listener.accept()[0] as stream:
                    stream.settimeout(5)
                    exercise(vm, Adapter(stream), log, screenshots)
            finally:
                if vm.poll() is None:
                    vm.terminate()
                try:
                    vm.wait(5)
                except subprocess.TimeoutExpired:
                    vm.kill()
                if log.exists():
                    trace = log.read_text(errors="replace")
                    if screenshots:
                        (screenshots / "ecm.log").write_text(trace)
                    for line in trace.splitlines():
                        if any(s in line for s in ["EHCI", "ECM", "panic", "DHCP", "gateway echo", "network started"]):
                            print(line)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    parser.add_argument("--kvm", action="store_true")
    parser.add_argument("--screenshots", type=Path)
    args = parser.parse_args()
    if args.screenshots:
        args.screenshots.mkdir(parents=True, exist_ok=True)
    run(args.iso.resolve(), args.kvm, args.screenshots.resolve() if args.screenshots else None)
