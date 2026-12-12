"""Generate a .res for bres_services.rs with three original 3x2 images."""
from pathlib import Path
import struct
import sys


def entry(kind, number, data):
    header = struct.pack("<IIHHHHIHHII", len(data), 32, 65535, kind, 65535,
                         number, 0, 0, 0, 0, 0)
    return header + data + bytes(-len(data) % 4)


def bitmap(depth, compression, palette, pixels):
    header = struct.pack("<IiiHHIIiiII", 40, 3, 2, 1, depth, compression,
                         len(pixels), 0, 0, len(palette) // 4, 0)
    return header + palette + pixels


if __name__ == "__main__":
    # Each bottom-up image has a blue pixel at top right and bottom left.
    colors = bytes.fromhex("0000ff00 ff000000")
    indexed = bytes.fromhex("01000000 00000100")
    runs = bytes.fromhex("0101 0200 0000 0003 00000100 0001")
    bgr = bytes.fromhex("ff0000 0000ff 0000ff 000000 0000ff 0000ff ff0000 000000")
    Path(sys.argv[1]).write_bytes(
        entry(0, 0, b"")
        + entry(2, 101, bitmap(8, 0, colors, indexed))
        + entry(2, 102, bitmap(8, 1, colors, runs))
        + entry(2, 103, bitmap(24, 0, b"", bgr))
    )
