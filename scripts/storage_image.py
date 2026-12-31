"""Author a new, empty owned data volume. Existing images are never rewritten."""
from pathlib import Path
import argparse,os,struct,zlib

FILES=16
CAPACITY=1<<20
ROOT_BYTES=65536
RECORD_BYTES=2112
SECTORS=2*ROOT_BYTES//512+FILES*2*CAPACITY//512
# Record count, including directories, to the length limit of one file.
LAYOUTS={FILES: CAPACITY, 30: CAPACITY, 320: CAPACITY, 640: 8*CAPACITY}

def geometry(files):
    """Bytes in one root bank and in one file extent, then total sectors."""
    if files not in LAYOUTS:
        raise ValueError('unsupported DOSFS geometry')
    capacity = LAYOUTS[files]
    # The kernel derives the bank size from these same fixed geometries.
    bank = ((64 + files*RECORD_BYTES + 4 + ROOT_BYTES - 1) // ROOT_BYTES) * ROOT_BYTES
    return bank, capacity, 2*bank//512 + files*2*capacity//512

def sparse(disk):
    """NTFS allocates an extended file in full unless it is marked sparse."""
    if os.name != 'nt':
        return
    import ctypes, msvcrt
    from ctypes import wintypes
    control=ctypes.WinDLL('kernel32', use_last_error=True).DeviceIoControl
    control.argtypes=[wintypes.HANDLE, wintypes.DWORD, wintypes.LPVOID, wintypes.DWORD,
                      wintypes.LPVOID, wintypes.DWORD, ctypes.POINTER(wintypes.DWORD),
                      wintypes.LPVOID]
    control.restype=wintypes.BOOL
    returned=wintypes.DWORD()
    FSCTL_SET_SPARSE=0x900c4
    # Other filesystems can refuse. The image is then merely larger on disk.
    control(msvcrt.get_osfhandle(disk.fileno()), FSCTL_SET_SPARSE, None, 0, None, 0,
            ctypes.byref(returned), None)

def create(path, *, files=FILES):
    bank, capacity, sectors = geometry(files)
    path=Path(path)
    root=bytearray(bank)
    struct.pack_into('<8sIIQQQQI',root,0,b'DOSFS01\0',1,files,1,1<<40,sectors,capacity,RECORD_BYTES)
    struct.pack_into('<I',root,bank-4,zlib.crc32(root[:-4]))
    with path.open('xb') as disk:
        sparse(disk)
        disk.write(root)
        # Extending with truncate would write every zero on Windows.
        disk.seek(sectors*512 - 512)
        disk.write(bytes(512))
        disk.flush()
        os.fsync(disk.fileno())
    return path

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('path',type=Path)
    p.add_argument('--files', type=int, choices=tuple(LAYOUTS), default=FILES,
                   help='DOSFS record count, including directories (default 16). '
                        'Files can be 8 MiB with 640 records and 1 MiB otherwise')
    args=p.parse_args()
    create(args.path, files=args.files)
    print(f'Created owned data volume: {args.path} ({Path(args.path).stat().st_size} bytes)')
