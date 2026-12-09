"""Assign distinct optional-header metadata to the authored PE test fixture."""
import pathlib
import struct
import sys

if len(sys.argv) != 3:
    raise SystemExit("usage: section_query_fixture.py RAW_IMAGE.dll QUERY_IMAGE.dll")
source, destination = map(pathlib.Path, sys.argv[1:])
data = bytearray(source.read_bytes())
nt = struct.unpack_from("<I", data, 60)[0]
optional = nt + 24
if data[:2] != b"MZ" or data[nt:nt + 4] != b"PE\0\0" or struct.unpack_from("<H", data, optional)[0] != 0x20B:
    raise SystemExit("expected the authored x64 PE fixture")
# Metadata only. The image contents and relocation records are unchanged.
struct.pack_into("<HH", data, optional + 40, 6, 1)
struct.pack_into("<HH", data, optional + 48, 6, 2)
struct.pack_into("<Q", data, optional + 72, 0x2500123)
struct.pack_into("<Q", data, optional + 80, 0x1234)
struct.pack_into("<I", data, optional + 64, 0x12345678)
struct.pack_into("<I", data, optional + 104, 0x1020304)
destination.write_bytes(data)
