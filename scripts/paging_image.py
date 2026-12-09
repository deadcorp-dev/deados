"""Create a new, dedicated DeadOS paging device (never format an existing disk)."""
import argparse
from pathlib import Path
import struct


PAGE_SIZE = 4096
MAX_SLOTS = 65535


def create(path: Path, slots: int = MAX_SLOTS) -> None:
    if not 1 <= slots <= MAX_SLOTS:
        raise ValueError(f"paging slot count must be between 1 and {MAX_SLOTS}")
    with path.open("xb") as disk:
        disk.write(struct.pack("<8sII", b"DOSPAGE1", 1, slots))
        disk.truncate((slots + 1) * PAGE_SIZE)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--slots", type=int, default=MAX_SLOTS,
                        help="number of 4 KiB slots (default: 65535, 256 MiB image)")
    args = parser.parse_args()
    create(args.output, args.slots)
