"""Author a new, empty owned data volume. Existing images are never rewritten."""
from pathlib import Path
import argparse,struct,zlib

FILES=16
CAPACITY=1<<20
ROOT_BYTES=65536
RECORD_BYTES=2112
SECTORS=2*ROOT_BYTES//512+FILES*2*CAPACITY//512

def create(path, *, files=FILES):
    if files not in (FILES, 30, 320):
        raise ValueError('unsupported DOSFS geometry')
    # The kernel derives the bank size from these same fixed geometries.
    bank = ((64 + files*RECORD_BYTES + 4 + ROOT_BYTES - 1) // ROOT_BYTES) * ROOT_BYTES
    sectors = 2*bank//512 + files*2*CAPACITY//512
    path=Path(path)
    root=bytearray(bank)
    struct.pack_into('<8sIIQQQQI',root,0,b'DOSFS01\0',1,files,1,1<<40,sectors,CAPACITY,RECORD_BYTES)
    struct.pack_into('<I',root,bank-4,zlib.crc32(root[:-4]))
    with path.open('xb') as disk:
        disk.write(root)
        disk.truncate(sectors*512)
        disk.flush()
        import os
        os.fsync(disk.fileno())
    return path

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('path',type=Path)
    p.add_argument('--files', type=int, choices=(FILES, 30, 320), default=FILES,
                   help='DOSFS record count, including directories (default 16)')
    args=p.parse_args()
    create(args.path, files=args.files)
    print(f'Created owned data volume: {args.path} ({Path(args.path).stat().st_size} bytes)')
