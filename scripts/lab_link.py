"""DL1 development protocol inside a paired TLS connection."""
import hashlib
import io
import re
import struct
import zlib

MAX = 4093
LIMIT = 32 * 1024 * 1024
RESERVED = re.compile(r"(?:CON|PRN|NUL|AUX|COM\d|LPT\d)(?:\.|$)", re.I)


def relative(name):
    parts = name.split("/")
    if len(name) > 200 or any(
        not re.fullmatch(r"[a-zA-Z0-9_ .-]{1,100}", p) or p.endswith((" ", "."))
        or p.split(".")[0].endswith(" ") or RESERVED.match(p) for p in parts
    ):
        raise ValueError(f"Unsupported development path {name!r}")
    return name.encode("ascii")


class GuestError(Exception):
    def __init__(self, code):
        self.code = code
        super().__init__(f"DeadOS error {code}")


def exact(tls, count):
    data = bytearray()
    while len(data) < count:
        block = tls.recv(count - len(data))
        if not block:
            raise ConnectionError("DeadOS disconnected")
        data.extend(block)
    return bytes(data)


def check(condition):
    if not condition:
        raise ConnectionError("Invalid or incomplete DL1 response")


class Link:
    def __init__(self, tls):
        self.tls = tls
        self.tick = None
        _, banner = self.read(b"V")
        check(banner in (b"DL1", b"DL1 screen"))
        self.screen_enabled = banner == b"DL1 screen"

    def send(self, op, payload=b""):
        if len(payload) > MAX or len(op) != 1:
            raise ValueError("Frame too large")
        self.tls.sendall(struct.pack(">H", len(payload) + 1) + op + payload)

    def read(self, allowed=b"K"):
        size, = struct.unpack(">H", exact(self.tls, 2))
        check(1 <= size <= MAX + 1)
        frame = exact(self.tls, size)
        op, data = frame[:1], frame[1:]
        if op == b"E":
            check(len(data) == 4)
            raise GuestError(int.from_bytes(data, "little"))
        check(op in allowed)
        return op, data

    def request(self, op, data=b""):
        self.send(op, data)
        return self.read()[1]

    def digest(self, name):
        try:
            digest = self.request(b"H", relative(name))
            check(len(digest) == 32)
            return digest
        except GuestError as e:
            if e.code not in (2, 3):
                raise
            return None

    def put(self, name, data):
        if len(data) > LIMIT:
            raise ValueError("File exceeds the development volume limit")
        digest = hashlib.sha256(data).digest()
        self.send(b"P", struct.pack("<I", len(data)) + digest + relative(name))
        self.read(b"R")
        for i in range(0, len(data), MAX):
            self.send(b"D", data[i:i + MAX])
        check(self.read()[1] == digest)

    def get(self, name, limit=LIMIT):
        self.send(b"G", relative(name))
        out = io.BytesIO()
        digest = hashlib.sha256()
        while True:
            op, data = self.read(b"DK")
            if op == b"K":
                check(digest.digest() == data)
                return out.getvalue()
            check(data and out.tell() + len(data) <= limit)
            digest.update(data)
            out.write(data)

    def job(self, name, emit, cancel):
        self.send(b"J", name.encode("ascii"))
        while True:
            op, data = self.read(b"OK")
            if op == b"K":
                check(len(data) == 4)
                return int.from_bytes(data, "little")
            if data:
                emit(data)
            if self.tick:
                self.tick()
            self.send(b"C" if cancel() else b"R")

    def logs(self, cursor):
        while True:
            packet = self.request(b"L", struct.pack("<Q", cursor))
            check(len(packet) >= 8)
            start, = struct.unpack("<Q", packet[:8])
            data = packet[8:]
            yield start, data
            cursor = start + len(data)
            if len(packet) < MAX:
                break

    def screenshot(self):
        self.send(b"S")
        _, dims = self.read(b"R")
        check(len(dims) == 8)
        width, height = struct.unpack("<II", dims)
        check(0 < width <= 8192 and 0 < height <= 8192 and width * height <= LIMIT // 4)
        digest = hashlib.sha256(dims)
        rgb = bytearray()
        expected = 3 * width * height
        while True:
            op, data = self.read(b"DK")
            if op == b"K":
                check(len(rgb) == expected and digest.digest() == data)
                return width, height, rgb
            check(data and len(data) % 4 == 0)
            digest.update(data)
            for count, b, g, r in struct.iter_unpack("4B", data):
                check(count and len(rgb) + 3 * count <= expected)
                rgb.extend(bytes((r, g, b)) * count)


def png(width, height, rgb):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    stride = width * 3
    rows = b"".join(b"\0" + rgb[i:i + stride] for i in range(0, len(rgb), stride))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(rows, 3)) + chunk(b"IEND", b""))
