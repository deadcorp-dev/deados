"""Extract the native-cell glyphs from the packaged ReactOS UniVGA font."""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont
root = Path(__file__).resolve().parents[1]
font = ImageFont.truetype(str(root / "fonts/reactos-vga/UniVGA16.ttf"), 16)
assert font.getlength("M") == 8
glyphs = bytearray()
mapping = []
for code in range(256):
    char = bytes([code]).decode("cp437")
    mapping.append(ord(char))
    image = Image.new("1", (8, 16))
    if code >= 32:
        ImageDraw.Draw(image).text((0, 0), char, font=font, fill=1)
    for y in range(16):
        glyphs.append(sum((1 << (7-x)) for x in range(8) if image.getpixel((x,y))))
(root / "user/win32/src/console_font.bin").write_bytes(glyphs)
(root / "user/win32/src/console_codepage.rs").write_text(
    "// DOS CP437 Unicode mapping for the packaged 8x16 console glyphs.\n"
    "pub const CP437: [u16; 256] = [\n" +
    "".join("    " + ", ".join(f"0x{u:04x}" for u in mapping[i:i+8]) + ",\n"
            for i in range(0, 256, 8)) + "];\n", encoding="utf-8")
