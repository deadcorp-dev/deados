"""Author a new, empty owned data volume. Existing images are never rewritten."""
from pathlib import Path
import argparse,struct,zlib

FILES=16
CAPACITY=1<<20
ROOT_BYTES=65536
RECORD_BYTES=2112
SECTORS=2*ROOT_BYTES//512+FILES*2*CAPACITY//512

def create(path):
    path=Path(path)
    root=bytearray(ROOT_BYTES)
    struct.pack_into('<8sIIQQQQI',root,0,b'DOSFS01\0',1,FILES,1,1<<40,SECTORS,CAPACITY,RECORD_BYTES)
    struct.pack_into('<I',root,ROOT_BYTES-4,zlib.crc32(root[:-4]))
    with path.open('xb') as disk:
        disk.write(root)
        disk.truncate(SECTORS*512)
        disk.flush()
        import os
        os.fsync(disk.fileno())
    return path

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('path',type=Path)
    args=p.parse_args()
    create(args.path)
    print(f'Created owned data volume: {args.path} ({SECTORS*512} bytes)')
