"""Check a recorded static import gap against the built x64 provider DLLs."""
import argparse
from collections import Counter
from pathlib import Path

from pe_contract import Image
from runtime import PROVIDER_ORDINALS, ROOT


def check(baseline, output, verbose, probe=None):
    imported = Image(probe).imports() if probe is not None else None
    absent = []
    runtime = Image(output / "deados_runtime.dll").exports()
    providers = {}
    seen = set()
    remaining = Counter()
    ordinals = {(dll, number): name for (dll, name), number in PROVIDER_ORDINALS.items()}
    for line in baseline.read_text(encoding="utf-8").splitlines():
        if not line or line.startswith("#"):
            continue
        key, *clients = line.split()
        if key in seen or not clients:
            raise ValueError(f"invalid import record {line}")
        seen.add(key)
        dll, name = key.split("!")
        # Check the import lookup table before resolving ordinal aliases.
        # A named test of a function would miss a broken ordinal binding.
        if imported is not None and name not in imported.get(dll, []):
            absent.append(key)
        if dll not in providers:
            image = Image(output / dll) if (output / dll).is_file() else None
            providers[dll] = image, image.exports() if image else {}
        image, exports = providers[dll]
        if name.startswith("#"):
            ordinal = int(name[1:])
            name = ordinals.get((dll, ordinal))
            value = image.export_ordinal(ordinal) if image else None
        else:
            value = exports.get(name)
        if name and value == "deados_runtime." + name and isinstance(runtime.get(name), int):
            continue
        remaining[dll] += 1
        if verbose:
            print(line)
    if not seen:
        raise ValueError(f"{baseline} contains no import records")
    if imported is not None:
        print(f"{len(seen) - len(absent)}/{len(seen)} imported by {probe}")
        if absent:
            print("Probe lacks " + ", ".join(absent))
    for dll, count in sorted(remaining.items()):
        print(f"{dll} {count} unresolved")
    print(f"{len(seen) - remaining.total()}/{len(seen)} linked, behavior requires separate tests")
    return bool(remaining or absent)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("--verbose", action="store_true")
    parser.add_argument("--probe", type=Path, help="also check exact probe imports")
    args = parser.parse_args()
    raise SystemExit(check(args.baseline, ROOT / "target/user", args.verbose, args.probe))
