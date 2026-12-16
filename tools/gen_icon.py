"""Gera assets/srv-local.ico: o mesmo desenho do src/app/icon.rs (LED aceso).

Uso: python tools/gen_icon.py
"""
import struct, zlib, math, pathlib

PANEL, AMBER, LINE = (0x16, 0x14, 0x11), (0xFF, 0xB0, 0x00), (0x2E, 0x29, 0x21)

def render(size):
    s = float(size)
    top, bottom, border = s * 0.22, s * 0.78, max(s / 16, 1)
    cx, cy, r = s * 0.70, s * 0.5, s * 0.13
    rows = []
    for y in range(size):
        row = bytearray([0])
        for x in range(size):
            fx, fy = x + 0.5, y + 0.5
            if not (top <= fy < bottom):
                row += bytes(4); continue
            on_border = fy < top + border or fy >= bottom - border or fx < border or fx >= s - border
            d = math.hypot(fx - cx, fy - cy)
            slot = s * 0.16 < fx < s * 0.46 and int((fy - top) / (s / 8)) % 2 == 1
            c = AMBER if on_border else AMBER if d <= r else LINE if slot else PANEL
            row += bytes(c) + b"\xff"
        rows.append(bytes(row))
    raw = b"".join(rows)
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")

sizes = [16, 24, 32, 48, 64, 128, 256]
pngs = [render(n) for n in sizes]
header = struct.pack("<HHH", 0, 1, len(sizes))
offset = 6 + 16 * len(sizes)
entries = b""
for n, png in zip(sizes, pngs):
    entries += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(png), offset)
    offset += len(png)
out = pathlib.Path(__file__).resolve().parent.parent / "assets" / "srv-local.ico"
out.write_bytes(header + entries + b"".join(pngs))
print(out)
