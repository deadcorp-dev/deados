"""Build RISC-V PE files. rustc has no Windows target for this processor, so
rust-lld links ordinary ELF objects, and this turns the result into a PE file."""
from pathlib import Path
from struct import calcsize, pack, pack_into, unpack_from
import subprocess
import tempfile

TARGET = "riscv64gc-unknown-none-elf"
# The profile RVA22 with the vector extension
FEATURES = "+zba,+zbb,+zbs,+v"
SCRIPT = Path(__file__).with_suffix(".ld")
MACHINE = 0x5064  # IMAGE_FILE_MACHINE_RISCV64
PAGE = 0x1000
FILE_ALIGNMENT = 0x200
PROGRAM_BASE = 0x140000000
LIBRARY_BASE = 0x180000000

# ELF
RELA, NOBITS = 4, 8
ALLOCATED = 2
RELATIVE = 3  # R_RISCV_RELATIVE

# PE section flags
CODE = 0x60000020
READ_ONLY = 0x40000040
READ_WRITE = 0xC0000040
DISCARDABLE = 0x42000040

MACROS = """
.macro rva symbol
    .reloc ., R_RISCV_ADD32, \\symbol
    .reloc ., R_RISCV_SUB32, __ImageBase
    .word 0
.endm
.macro uses symbol
    .reloc ., R_RISCV_NONE, \\symbol
.endm
"""


def run(command):
    subprocess.run([str(part) for part in command], check=True)


def linker():
    root = subprocess.run(["rustc", "--print", "sysroot"], check=True, text=True,
                          stdout=subprocess.PIPE).stdout.strip()
    return next(Path(root).glob("lib/rustlib/*/bin/rust-lld*"))


def declarations(exports):
    """Read entries as in a module definition file: name[=target] [@ordinal [NONAME]]."""
    result, used = [], set()
    for entry in exports:
        head, *rest = entry.split()
        name, _, target = head.partition("=")
        ordinal = None
        if rest and rest[0].startswith("@"):
            ordinal = int(rest.pop(0)[1:])
            if ordinal in used or not 0 < ordinal < 65536:
                raise ValueError(f"export ordinal in {entry!r}")
            used.add(ordinal)
        hidden = rest == ["NONAME"] and ordinal is not None
        if rest and not hidden:
            raise ValueError(f"export {entry!r}")
        result.append([name, target or name, ordinal, hidden])
    if len({name for name, *_ in result}) != len(result):
        raise ValueError("an export has two entries")
    # Like the Microsoft linker, number the others after the highest ordinal.
    free = max(used, default=0) + 1
    for entry in result:
        if entry[2] is None:
            entry[2], free = free, free + 1
    return result


def section(name, flags="a"):
    return f'.section "{name}", "{flags}", @progbits'


def imports(library, exports):
    """Thunks for a DLL's functions, and its part of the import table. The
    linker drops what nothing uses."""
    lines = [
        section(f".idata$2.{library}"),
        "descriptor: rva lookup", ".word 0, 0", "rva library", "rva addresses",
        "uses lookup_end", "uses addresses_end",
        section(f".idata$4.{library}.!"), "lookup:",
        section(f".idata$4.{library}.~"), "lookup_end: .quad 0",
        section(f".idata$5.{library}.!"), "addresses:",
        section(f".idata$5.{library}.~"), "addresses_end: .quad 0",
        section(f".idata$6.{library}"), f'library: .asciz "{library}"',
    ]
    for index, (name, _, ordinal, hidden) in enumerate(declarations(exports)):
        if hidden:
            value = f".quad {1 << 63 | ordinal:#x}"
        else:
            value = f"rva hint{index}\n.word 0"
            lines += [section(f".idata$6.{library}.{index}"), ".balign 2",
                      f'hint{index}: .half 0\n.asciz "{name}"']
        lines += [
            section(f".idata$4.{library}.{index:05}"), f"lookup{index}:", "uses descriptor", value,
            section(f".idata$5.{library}.{index:05}"), f".globl __imp_{name}", f"__imp_{name}:",
            f"uses lookup{index}", value,
            section(f".text.import.{name}", "ax"), f".globl {name}", f".type {name}, @function",
            f"{name}:", f"1: auipc t1, %pcrel_hi(__imp_{name})",
            "ld t1, %pcrel_lo(1b)(t1)", "jr t1",
        ]
    return MACROS + "\n".join(lines) + "\n"


def exports_table(library, exports):
    """The export directory. A target with a dot is another DLL's function."""
    entries = {ordinal: (name, target, hidden)
               for name, target, ordinal, hidden in declarations(exports)}
    first, last = min(entries), max(entries)
    names = sorted((name, ordinal) for ordinal, (name, _, hidden) in entries.items() if not hidden)
    lines = [section(".edata"), ".word 0, 0, 0", "rva library",
             f".word {first}, {last - first + 1}, {len(names)}",
             "rva functions", "rva names", "rva ordinals", "functions:"]
    texts = [f'library: .asciz "{library}"']
    for ordinal in range(first, last + 1):
        _, target, _ = entries.get(ordinal, (None, None, None))
        if target is None:
            lines.append(".word 0")
        elif "." in target:
            lines.append(f"rva forward{ordinal}")
            texts.append(f'forward{ordinal}: .asciz "{target}"')
        else:
            lines.append(f"rva {target}")
    lines.append("names:")
    for name, ordinal in names:
        lines.append(f"rva name{ordinal}")
        texts.append(f'name{ordinal}: .asciz "{name}"')
    lines += ["ordinals:", *(f".half {ordinal - first}" for _, ordinal in names), *texts]
    return MACROS + "\n".join(lines) + "\n"


def assemble(folder, name, text):
    """rustc has the only RISC-V assembler that the toolchain includes."""
    source, output = folder / f"{name}.rs", folder / f"{name}.o"
    (folder / f"{name}.s").write_text(text)
    source.write_text(f'#![no_std]\ncore::arch::global_asm!(include_str!("{name}.s"));\n')
    run(["rustc", "--edition", "2024", "--target", TARGET, "--crate-type", "lib",
         "--crate-name", "table", "--emit", f"obj={output}", source])
    return output


class Elf:
    """The parts of a linked ELF file that the conversion needs."""

    def __init__(self, data):
        if data[:6] != b"\x7fELF\x02\x01" or unpack_from("<H", data, 18)[0] != 243:
            raise ValueError("not a 64-bit RISC-V ELF file")
        self.data = data
        self.entry, _, table = unpack_from("<QQQ", data, 24)
        count, names = unpack_from("<HH", data, 60)
        headers = [unpack_from("<IIQQQQIIQQ", data, table + 64 * index) for index in range(count)]
        strings = headers[names][4]
        self.sections = {self.text(strings + header[0]): header for header in headers[1:]}
        self.symbols = {}
        _, _, _, _, start, size, link, *_ = self.sections[".symtab"]
        for at in range(start, start + size, 24):
            name, _, _, place, value, _ = unpack_from("<IBBHQQ", data, at)
            if place:
                self.symbols[self.text(headers[link][4] + name)] = value

    def text(self, at):
        return self.data[at:self.data.index(b"\0", at)].decode()

    def address(self, name):
        """Where an output section starts and ends in memory."""
        header = self.sections.get(name)
        return (header[3], header[3] + header[5]) if header and header[5] else (0, 0)

    def contents(self, name):
        header = self.sections.get(name)
        return b"" if header is None or header[1] == NOBITS else self.data[header[4]:][:header[5]]

    def relocations(self):
        """Places that hold an address, and the address if the image is at zero."""
        for name, header in self.sections.items():
            if header[1] != RELA:
                continue
            for at in range(header[4], header[4] + header[5], calcsize("<QQq")):
                place, kind, value = unpack_from("<QQq", self.data, at)
                if kind != RELATIVE:
                    raise ValueError(f"relocation type {kind:#x} in {name}")
                yield place, value


def aligned(value, unit):
    return -(-value // unit) * unit


def relocation_table(places):
    """Base relocations of type DIR64."""
    table, pages = b"", {}
    for place in sorted(places):
        pages.setdefault(place & -PAGE, []).append(10 << 12 | place % PAGE)
    for page, entries in pages.items():
        entries += [0] * (len(entries) % 2)
        table += pack(f"<II{len(entries)}H", page, 8 + 2 * len(entries), *entries)
    return table


def convert(data, *, base, library, stack=(1 << 20, PAGE)):
    """Turn a file that `link` has made into a PE file."""
    elf = Elf(data)
    kept = {".text", ".rdata", ".data", ".bss"}
    image_end = max(elf.address(name)[1] for name in kept)
    for name, header in elf.sections.items():
        if header[2] & ALLOCATED and header[5] and name not in kept and header[3] < image_end:
            raise ValueError(f"section {name} has no place in a PE file")

    contents = {name: bytearray(elf.contents(name)) for name in (".text", ".rdata", ".data")}
    places = []
    for place, value in elf.relocations():
        name = next(name for name in contents
                    if elf.address(name)[0] <= place < elf.address(name)[1])
        pack_into("<Q", contents[name], place - elf.address(name)[0], base + value)
        places.append(place)

    # Name, address, size in memory, bytes, flags
    sections = []
    for name, flags in ((".text", CODE), (".rdata", READ_ONLY), (".data", READ_WRITE)):
        start, end = elf.address(name)
        if name == ".data":
            zeroed = elf.address(".bss")
            start, end = start or zeroed[0], max(end, zeroed[1])
        if end:
            sections.append((name, start, end - start, bytes(contents[name]), flags))
    directories = {0: ("__export_start", "__export_end"), 1: ("__import_start", "__import_end")}
    directories = {index: (elf.symbols[start], elf.symbols[end] - elf.symbols[start])
                   for index, (start, end) in directories.items()}
    if places:
        table = relocation_table(places)
        start = aligned(image_end, PAGE)
        sections.append((".reloc", start, len(table), table, DISCARDABLE))
        directories[5] = (start, len(table))

    header_bytes = aligned(64 + 24 + 240 + 40 * len(sections), FILE_ALIGNMENT)
    table, body = b"", b""
    for name, start, size, content, flags in sections:
        raw = aligned(len(content), FILE_ALIGNMENT)
        table += pack("<8sIIIIIIHHI", name.encode(), size, start, raw,
                      header_bytes + len(body) if raw else 0, 0, 0, 0, 0, flags)
        body += content.ljust(raw, b"\0")

    def total(flag):
        return sum(aligned(len(content), FILE_ALIGNMENT)
                   for *_, content, flags in sections if flags & flag)

    _, start, size, *_ = sections[-1]
    # Executable, and aware of large addresses
    characteristics = 0x22 | (0x2000 if library else 0)
    header = b"MZ".ljust(60, b"\0") + pack("<I", 64)
    header += pack("<4sHHIIIHH", b"PE\0\0", MACHINE, len(sections), 0, 0, 0, 240, characteristics)
    header += pack("<HBBIIIII", 0x20B, 0, 0, total(0x20), total(0x40), 0, elf.entry,
                   elf.address(".text")[0])
    header += pack("<QIIHHHHHHIIIIHHQQQQII", base, PAGE, FILE_ALIGNMENT, 10, 0, 0, 0, 10, 0, 0,
                   aligned(start + size, PAGE), header_bytes, 0, 3,
                   # High addresses, any base, no code in data, no terminal server warning
                   0x160 if library else 0x8160,
                   *stack, 1 << 20, PAGE, 0, 16)
    for index in range(16):
        address, size = directories.get(index, (0, 0))
        header += pack("<II", address if size else 0, size)
    return (header + table).ljust(header_bytes, b"\0") + body


def link(output, objects, *, entry=None, library=None, exports=(), providers=None, base=None,
         stack=(1 << 20, PAGE)):
    """Link objects and archives to a PE file. `library` is the DLL's name, or
    None for a program. `providers` maps the DLLs that it may use to their
    exports."""
    base = base or (LIBRARY_BASE if library else PROGRAM_BASE)
    with tempfile.TemporaryDirectory(prefix="deados-pe-") as folder:
        folder = Path(folder)
        tables = [assemble(folder, f"imports{index}", imports(name, names))
                  for index, (name, names) in enumerate((providers or {}).items())]
        if exports:
            tables.append(assemble(folder, "exports", exports_table(library, exports)))
        linked = folder / "linked.elf"
        # The kernel applies relocations to read-only sections before they run.
        run([linker(), "-flavor", "gnu", "-pie", "--no-dynamic-linker", "-z", "notext",
             "-z", "norelro", "-z", f"max-page-size={PAGE}", "--gc-sections", "--strip-debug",
             "-T", SCRIPT, "-e", entry or "0", "-o", linked, *tables, *objects])
        Path(output).write_bytes(convert(linked.read_bytes(), base=base, library=bool(library),
                                         stack=stack))


def compile_rust(source, output, *flags):
    """Compile one source file without dependencies to an archive for `link`."""
    result = subprocess.run(
        ["rustc", "--edition", "2024", "--target", TARGET, "--crate-type", "staticlib",
         "-Copt-level=s", "-Cpanic=abort", "-Clto=fat", f"-Ctarget-feature={FEATURES}",
         "-Dwarnings", *flags, str(source), "-o", str(output)], stderr=subprocess.PIPE, text=True)
    # Without an error, this only says that the vector feature is not stable.
    if result.returncode:
        raise SystemExit(result.stderr)
