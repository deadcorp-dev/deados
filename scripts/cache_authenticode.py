"""Make a short-lived Windows trust result cache for an offline lab build.

Run on the Windows build host. Only WVT's generic, noninteractive, stateless
file action is recorded. Keep the output with private build artifacts.
"""
import argparse
import ctypes as c
import hashlib
from pathlib import Path
import struct
import time
import uuid


class File(c.Structure):
    _fields_ = [('size', c.c_uint32), ('path', c.c_wchar_p),
                ('handle', c.c_void_p), ('subject', c.c_void_p)]


class Data(c.Structure):
    _fields_ = [('size', c.c_uint32), ('policy', c.c_void_p), ('sip', c.c_void_p),
                ('ui', c.c_uint32), ('revocation', c.c_uint32), ('choice', c.c_uint32),
                ('file', c.POINTER(File)), ('state', c.c_uint32), ('handle', c.c_void_p),
                ('url', c.c_void_p), ('flags', c.c_uint32), ('context', c.c_uint32),
                ('settings', c.c_void_p)]


def verify(path):
    import msvcrt
    import os
    from ctypes import wintypes as w
    if c.sizeof(Data) != 88 or c.sizeof(File) != 32:
        raise RuntimeError("Use a 64-bit Windows build host")
    path = path.resolve(strict=True)
    if path.suffix.lower() not in ('.exe', '.dll'):
        raise ValueError('Only PE application files are supported')
    k = c.WinDLL('kernel32', use_last_error=True)
    k.CreateFileW.argtypes = [w.LPCWSTR, w.DWORD, w.DWORD, c.c_void_p, w.DWORD, w.DWORD, w.HANDLE]
    k.CreateFileW.restype = w.HANDLE
    k.CloseHandle.argtypes = [w.HANDLE]
    verify_file = c.WinDLL('wintrust').WinVerifyTrust
    verify_file.argtypes = [w.HWND, c.c_void_p, c.POINTER(Data)]
    verify_file.restype = c.c_int32
    # Deny writes and deletion while verifying and hashing the same open file.
    handle = k.CreateFileW(str(path), 0x80000000, 1, None, 3, 0, None)
    if handle == c.c_void_p(-1).value:
        raise c.WinError(c.get_last_error())
    try:
        fd = msvcrt.open_osfhandle(handle, os.O_RDONLY | os.O_BINARY)
    except Exception:
        k.CloseHandle(handle)
        raise
    with os.fdopen(fd, 'rb') as stream:
        action = c.create_string_buffer(uuid.UUID('00aac56b-cd44-11d0-8cc2-00c04fc295ee').bytes_le)
        info = File(c.sizeof(File), str(path), handle, None)
        data = Data(c.sizeof(Data), None, None, 2, 0, 1, c.pointer(info))
        checked = time.time_ns() // 100 + 116444736000000000
        status = verify_file(-1, action, c.byref(data))
        if status != 0:
            raise ValueError(f'{path.name} failed WinVerifyTrust (0x{status & 0xffffffff:08x})')
        stream.seek(0)
        digest = hashlib.file_digest(stream, "sha256").digest()
        size = os.fstat(fd).st_size
    return struct.pack('<QQ4s32s', checked, size, path.suffix.lower().encode('ascii'), digest)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    parser.add_argument('files', nargs='+', type=Path)
    args = parser.parse_args()
    records = [verify(path) for path in args.files]
    with args.output.open('xb') as f:
        f.write(b'WVTFILE1')
        f.writelines(records)
