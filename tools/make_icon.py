"""Generate assets/icon.ico procedurally (stdlib only: no Pillow needed).

    python tools/make_icon.py

Motif: a dark chassis grid with a glowing orange hex power core and a cyan
packet diamond, the game's "energy routed through a grid" idea. Each size is
rendered with 4x4 supersampling and stored as a PNG entry inside the .ico,
which Windows Vista+ and rc.exe both accept.
"""

import math
import os
import struct
import zlib

SIZES = [16, 24, 32, 48, 64, 128, 256]
SS = 4  # supersamples per axis


def clamp(x, lo=0.0, hi=1.0):
    return max(lo, min(hi, x))


def sd_round_box(px, py, half, r):
    qx, qy = abs(px) - half + r, abs(py) - half + r
    return math.hypot(max(qx, 0), max(qy, 0)) + min(max(qx, qy), 0) - r


def sd_hexagon(px, py, r):
    # Flat-top regular hexagon signed distance (iq).
    kx, ky, kz = -0.866025404, 0.5, 0.577350269
    px, py = abs(px), abs(py)
    d = 2 * min(kx * px + ky * py, 0)
    px -= d * kx
    py -= d * ky
    px -= clamp(px, -kz * r, kz * r)
    py -= r
    return math.hypot(px, py) * (1 if py > 0 else -1)


def sd_diamond(px, py, r):
    return (abs(px) + abs(py) - r) * 0.7071


def over(dst, src, a):
    """Alpha-composite src (rgb) with coverage a over dst (rgba premult-ish)."""
    r, g, b, da = dst
    return (r + (src[0] - r) * a, g + (src[1] - g) * a, b + (src[2] - b) * a, da + (1 - da) * a)


def shade(x, y):
    """x, y in [-1, 1]. Returns (r, g, b, a) in 0..1."""
    px = (0.0, 0.0, 0.0, 0.0)
    # Background plate.
    d = sd_round_box(x, y, 0.94, 0.22)
    if d < 0:
        t = (y + 1) / 2
        bg = (0.07 + 0.05 * t, 0.08 + 0.05 * t, 0.10 + 0.06 * t)
        px = over(px, bg, 1.0)
        # Chassis grid lines (3x3).
        for k in (-1 / 3, 1 / 3):
            for v in (x, y):
                if abs(v - k) < 0.018:
                    px = over(px, (0.30, 0.38, 0.48), 0.55)
        # Rim highlight.
        if d > -0.05:
            px = over(px, (0.45, 0.55, 0.65), 0.6)
    # Core glow.
    r = math.hypot(x, y)
    glow = clamp(1.0 - r / 0.75) ** 2
    if glow > 0 and d < 0:
        px = over(px, (1.0, 0.55, 0.15), glow * 0.55)
    # Hex core body + bright inner hex.
    h = sd_hexagon(x, y, 0.42)
    if h < 0:
        px = over(px, (0.95, 0.45, 0.12), 1.0)
        if h > -0.06:
            px = over(px, (1.0, 0.80, 0.45), 0.9)
    h2 = sd_hexagon(x, y, 0.22)
    if h2 < 0:
        px = over(px, (1.0, 0.90, 0.65), 1.0)
    # Packet diamond travelling out along the grid (right side).
    dm = sd_diamond(x - 0.66, y, 0.13)
    if dm < 0:
        px = over(px, (0.55, 0.95, 1.0), 1.0)
    return px


def render(size):
    rows = []
    for j in range(size):
        row = bytearray([0])  # PNG filter: none
        for i in range(size):
            acc = [0.0, 0.0, 0.0, 0.0]
            for sj in range(SS):
                for si in range(SS):
                    x = ((i + (si + 0.5) / SS) / size) * 2 - 1
                    y = ((j + (sj + 0.5) / SS) / size) * 2 - 1
                    r, g, b, a = shade(x, -y)
                    acc[0] += r * a
                    acc[1] += g * a
                    acc[2] += b * a
                    acc[3] += a
            n = SS * SS
            a = acc[3] / n
            if a > 0:
                rgb = [clamp(c / n / a) for c in acc[:3]]
            else:
                rgb = [0, 0, 0]
            row += bytes(int(round(c * 255)) for c in rgb) + bytes([int(round(a * 255))])
        rows.append(bytes(row))
    return png(size, size, b"".join(rows))


def png(w, h, raw):
    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)  # 8-bit RGBA
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def ico(images):
    header = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries, blobs = b"", b""
    for size, data in images:
        dim = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
        blobs += data
    return header + entries + blobs


def main():
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    out_dir = os.path.join(root, "assets")
    os.makedirs(out_dir, exist_ok=True)
    images = [(s, render(s)) for s in SIZES]
    with open(os.path.join(out_dir, "icon.ico"), "wb") as f:
        f.write(ico(images))
    with open(os.path.join(out_dir, "icon-256.png"), "wb") as f:
        f.write(dict(images)[256])
    print(f"wrote assets/icon.ico ({len(SIZES)} sizes) and assets/icon-256.png")


if __name__ == "__main__":
    main()
