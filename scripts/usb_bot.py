"""Read-only high-speed USB BOT peer for QEMU usb-redir, protocol v0.7."""
import select
import socket
from struct import Struct, pack, unpack
import subprocess
import time

from usb_receiver import Redir

DEVICE = bytes.fromhex("12 01 00 02 00 00 00 40 fe ca 02 00 00 01 00 00 00 01")
CONFIG = bytes.fromhex("09 02 20 00 01 01 00 80 32 09 04 00 00 02 08 06 50 00 "
                       "07 05 81 02 00 02 00 07 05 02 02 00 02 00")
RESET = (0x21, 0xff, 0, 0, 0)
CLEAR_IN = (2, 1, 0, 0x81, 0)
CLEAR_OUT = (2, 1, 0, 2, 0)
RECOVERY = [RESET, CLEAR_IN, CLEAR_OUT]
FAULTS = {1: "status stall", 2: "bad tag", 3: "phase", 4: "command stall",
          5: "short data", 6: "data stall", 7: "double stall", 8: "short status",
          9: "residue", 14: "status stall", 29: "command stall", 16384 - 65: "short data"}


class Storage(Redir):
    def __init__(self, stream, image, failure):
        super().__init__(stream)
        self.image = image
        self.failure = failure
        self.failed_reads = 0
        self.config = 0
        self.expected = []
        self.visited = set()
        self.faults = FAULTS
        self.retry = None
        self.phase = "command"
        self.tag = None

    def describe(self):
        types = bytearray([255] * 32)
        sizes = [0] * 32
        for i in [0, 16]:
            types[i], sizes[i] = 0, 64
        for i in [2, 17]:
            types[i], sizes[i] = 2, 512
        self.send(5, types + bytes(64) + pack("<32H", *sizes))
        self.send(4, pack("<I", 1) + b"".join(pack("<B31x", v) for v in [0, 8, 6, 0x50]))

    def control(self, data, ident):
        ep, req, rt, _, value, index, size = unpack("<BBBBHHH", data[:10])
        setup = (rt, req, value, index, size)
        result = b""
        if setup[:3] == (128, 6, 0x100):
            result = DEVICE[:size]
        elif setup[:3] == (128, 6, 0x200):
            result = CONFIG[:size]
        elif setup == (0xa1, 0xfe, 0, 0, 1):
            result = b"\0"
        elif not self.expected or setup != self.expected.pop(0):
            raise RuntimeError(f"Unexpected control {setup} after {self.tag}")
        status = 4 if setup == RESET and self.failure == "reset stall" else 0
        self.send(100, pack("<BBBBHHH", ep, req, rt, status, value, index, len(result)) + result, ident)

    def bulk(self, ep, length, payload):
        if self.expected:
            raise RuntimeError(f"Missing control requests {self.expected}")
        if self.phase == "command":
            if ep != 2 or length != 31 or len(payload) != 31 or payload[:4] != b"USBC":
                raise RuntimeError("Bad command wrapper")
            tag, count = unpack("<II", payload[4:12])
            if self.retry is not None and (tag == self.tag or payload[8:] != self.retry):
                raise RuntimeError("Wrong retry tag or changed request")
            self.retry = None
            self.tag, self.request = tag, payload[8:]
            self.fault = None
            opcode = payload[15]
            if opcode == 0:
                self.data = b""
            elif opcode == 0x12:  # SeaBIOS INQUIRY
                self.data = bytes([0, 0x80, 5, 2, 31]).ljust(count, b"\0")
            elif opcode == 0x25:
                self.data = pack(">II", len(self.image) // 512 - 1, 512)
            elif opcode == 0x28:
                lba = int.from_bytes(payload[17:21], "big")
                if payload[12] != 128 or count != 512 * int.from_bytes(payload[22:24], "big"):
                    raise RuntimeError("Bad READ(10) wrapper")
                if lba == 16384 - 65 and count != 32768:
                    raise RuntimeError("Missing full 32 KiB read at the end of the fixture")
                self.data = self.image[lba*512:lba*512+count]
                if self.failure and lba == 1:
                    self.failed_reads += 1
                    self.fault = self.failure
                    if self.failed_reads == 1 and self.failure != "command failed":
                        self.retry = self.request
                elif not self.failure and lba in self.faults and lba not in self.visited:
                    self.visited.add(lba)
                    self.fault = self.faults[lba]
                    if self.fault != "status stall":
                        self.retry = self.request
            else:
                raise RuntimeError(f"Unexpected opcode {opcode:#x}")
            if len(self.data) != count:
                raise RuntimeError("Length mismatch")
            if self.fault == "command stall":
                self.expected = RECOVERY.copy()
                return 4, b""
            self.phase = "data" if count else "status"
            return 0, b""
        if ep != 0x81 or payload:
            raise RuntimeError("Expected Bulk-IN")
        if self.phase == "data":
            if length != len(self.data):
                raise RuntimeError("Wrong data length")
            self.phase = "status"
            if self.fault == "data stall":
                self.expected = [CLEAR_IN]
                return 4, b""
            if self.fault == "short data":
                return 0, self.data[:37]
            # Poison data which must be discarded even if the transfer completed.
            return 0, bytes(length) if self.retry else self.data
        if length != 13:
            raise RuntimeError("Expected status")
        if self.fault in ("status stall", "double stall"):
            self.expected = [CLEAR_IN]
            self.fault = None if self.fault == "status stall" else "second stall"
            return 4, b""
        self.phase = "command"
        if self.retry:
            self.expected = [RESET] if self.fault == "reset stall" else RECOVERY.copy()
        if self.fault == "command failed":
            return 0, pack("<4sIIB", b"USBS", self.tag, len(self.data), 1)
        if self.fault in ("persistent", "reset stall"):
            return 0, pack("<4sIIB", b"USBS", self.tag, 0, 2)
        if self.fault == "second stall":
            return 4, b""
        status = pack("<4sIIB", b"USBS", self.tag ^ int(self.fault == "bad tag"),
                      int(self.fault == "residue"), 2 if self.fault in ("phase", "data stall") else 0)
        return 0, status[:9] if self.fault == "short status" else status

    def service(self):
        kind, length, ident = self.header.unpack(self.read(self.header.size))
        data = self.read(length)
        if kind == 0:
            self.send(0, pack("<64sI", b"DeadOS BOT test", 0x72))
            self.header = Struct("<IIQ")
            self.describe()
            self.send(1, bytes([2, 0, 0, 0]) + DEVICE[8:14])
        elif kind == 3:
            self.config = 0
        elif kind in (6, 7):
            if kind == 6:
                self.config = data[0]
                self.describe()
            self.send(8, bytes([0, self.config]), ident)
        elif kind == 100:
            self.control(data, ident)
        elif kind == 101:
            ep, _, size, stream_id, high = unpack("<BBHIH", data[:10])
            if high or stream_id or self.config != 1:
                raise RuntimeError("Unexpected bulk configuration")
            status, result = self.bulk(ep, size, data[10:])
            actual = size if ep == 2 and not status else len(result)
            self.send(101, pack("<BBHIH", ep, status, actual, 0, 0) + result, ident)
        elif kind != 21:
            raise RuntimeError(f"Unexpected usb-redir message {kind}")


def run_storage(folder, command, log, digest=None, failure=None):
    path = log.with_suffix(".sock")
    with socket.socket(socket.AF_UNIX) as listener:
        listener.bind(str(path))
        listener.listen(1)
        listener.settimeout(10)
        command += ["-device", "qemu-xhci,id=hc", "-device", "usb-kbd,bus=hc.0,port=1",
                    "-chardev", f"socket,id=redir,path={path.name}",
                    "-device", "usb-redir,chardev=redir,bus=hc.0,port=2"]
        with subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
            try:
                with listener.accept()[0] as stream:
                    stream.settimeout(5)
                    disk = Storage(stream, (folder / "usb.raw").read_bytes(), failure)
                    sent = False
                    deadline = time.monotonic() + 120
                    while vm.poll() is None and time.monotonic() < deadline:
                        text = log.read_text(errors="replace") if log.exists() else ""
                        if "panic" in text or "USB hotplug stopped" in text:
                            raise RuntimeError("Kernel or controller failure during BOT verification")
                        if failure and "USB storage removed" in text and "compositor present pid=" in text:
                            if not sent:
                                time.sleep(0.7)
                                vm.stdin.write(b"sendkey meta_l-r 85\n")
                                vm.stdin.flush()
                                sent = True
                            elif "desktop PE role=1 " in text:
                                expected_reads = 2 if failure == "persistent" else 1
                                if (disk.failed_reads != expected_reads or disk.expected or "disk D:" in text
                                        or "rejected=Device" not in text):
                                    raise RuntimeError(f"Incorrect retry or mount after {failure}")
                                print(f"BOT {failure}: attempts={disk.failed_reads}, no mount, Win+R passed", flush=True)
                                return
                        if select.select([stream], [], [], 0.1)[0]:
                            if not stream.recv(1, socket.MSG_PEEK):
                                break
                            disk.service()
                    if vm.wait(5) != 33 or failure:
                        raise RuntimeError("Unexpected BOT guest exit")
                    text = log.read_text(errors="replace")
                    if (disk.visited != set(FAULTS) or disk.expected or disk.retry
                            or f"USB storage verified sectors=16384 digest={digest:08x}" not in text
                            or "xHCI devices=2 DMA stopped" not in text):
                        raise RuntimeError(f"BOT recovery failed after {disk.visited}, pending {disk.expected}")
                    print(f"BOT recovery: {len(FAULTS)} injected faults, digest={digest:08x}, DMA stopped", flush=True)
            except Exception:
                if log.exists():
                    print(log.read_text(errors="replace")[-1400:], flush=True)
                raise
            finally:
                vm.terminate()
                try:
                    vm.wait(5)
                except subprocess.TimeoutExpired:
                    vm.kill()
