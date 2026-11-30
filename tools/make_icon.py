#!/usr/bin/env python3
"""Draws the app icon (the Travel gauge: green arc, tick marks, needle, two handles) with numpy and writes
assets/icon/icon-1024.png (full icon, rounded square) and assets/icon/foreground-432.png (just the gauge, for Android's
adaptive icon). Needs numpy only; every shape is an exact distance field, so the edges are anti-aliased.

    python3 tools/make_icon.py
"""
import pathlib
import struct
import zlib

import numpy as np

OUT = pathlib.Path(__file__).resolve().parent.parent / "assets" / "icon"


def write_png(path, rgba):
    h, w, _ = rgba.shape
    raw = b"".join(b"\x00" + rgba[y].tobytes() for y in range(h))
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def hexcolor(s):
    return np.array([int(s[i:i + 2], 16) for i in (1, 3, 5)], float) / 255.0


def cover(d):
    """Shape coverage (0..1) from a signed distance in pixels (negative inside)."""
    return np.clip(0.5 - d, 0.0, 1.0)


def seg(px, py, a, b):
    ax, ay = a
    bx, by = b
    dx, dy = bx - ax, by - ay
    t = np.clip(((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy), 0, 1)
    return np.hypot(px - (ax + t * dx), py - (ay + t * dy))


def draw(size, with_background, scale=1.0, shift=(0.0, 0.0)):
    """Everything is laid out on a 1024 grid and scaled to `size`."""
    k = size / 1024.0
    ys, xs = np.mgrid[0:size, 0:size].astype(float)
    px, py = (xs + 0.5) / k, (ys + 0.5) / k        # back to the 1024 grid
    rgb = np.zeros((size, size, 3))   # premultiplied colour
    alpha = np.zeros((size, size, 1))

    def paint(color, cov):
        nonlocal rgb, alpha
        c = cov[..., None]
        rgb = np.array(color)[None, None, :] * c + rgb * (1 - c)
        alpha = c + alpha * (1 - c)

    if with_background:
        # rounded square with a vertical gradient
        half, rad = 512.0, 230.0
        qx, qy = np.abs(px - 512) - (half - rad), np.abs(py - 512) - (half - rad)
        d = np.hypot(np.maximum(qx, 0), np.maximum(qy, 0)) + np.minimum(np.maximum(qx, qy), 0) - rad
        top, bottom = hexcolor("#323A45"), hexcolor("#14171C")
        t = (py / 1024.0)[..., None]
        grad = top * (1 - t) + bottom * t
        cov = cover(d * k)[..., None]
        rgb = grad * cov
        alpha = cov

    # the gauge, scaled about the middle of the picture
    cx, cy, r = 512.0, 650.0, 300.0
    gx = (px - 512) / scale + 512 - shift[0]
    gy = (py - 512) / scale + 512 - shift[1]
    if with_background:
        gy = gy + 40  # centre the gauge's visual weight in the square
    kk = k * scale

    # green arc (upper half of a ring), flat ends on the horizontal line
    rr = np.hypot(gx - cx, gy - cy)
    ring = np.abs(rr - r) - 56
    arc = np.maximum(ring, gy - cy)
    paint(hexcolor("#2EA043"), cover(arc * kk))
    # tick marks outside the arc
    for i in range(13):
        a = np.radians(180 + i * 15)
        big = i % 3 == 0
        p1 = (cx + (r + 82) * np.cos(a), cy + (r + 82) * np.sin(a))
        p2 = (cx + (r + (118 if big else 104)) * np.cos(a), cy + (r + (118 if big else 104)) * np.sin(a))
        paint(hexcolor("#9AA4B2"), cover((seg(gx, gy, p1, p2) - (8 if big else 5)) * kk))
    # needle and pivot
    tip = (cx + 262 * np.sin(np.radians(14)), cy - 262 * np.cos(np.radians(14)))
    paint(hexcolor("#E8ECF1"), cover((seg(gx, gy, (cx, cy), tip) - 15) * kk))
    paint(hexcolor("#E8ECF1"), cover((np.hypot(gx - cx, gy - cy) - 46) * kk))
    # the two range handles: white disc, blue ring, blue dot
    for hx in (cx - r, cx + r):
        dist = np.hypot(gx - hx, gy - cy)
        paint(hexcolor("#1F6FEB"), cover((dist - 70) * kk))
        paint(hexcolor("#FFFFFF"), cover((dist - 52) * kk))
        paint(hexcolor("#1F6FEB"), cover((dist - 22) * kk))

    out = np.zeros((size, size, 4))
    out[..., :3] = np.where(alpha > 1e-6, rgb / np.maximum(alpha, 1e-6), 0)
    out[..., 3:4] = alpha
    return (np.clip(out, 0, 1) * 255 + 0.5).astype(np.uint8)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    full = draw(1024, True)
    write_png(OUT / "icon-1024.png", full)
    # Android adaptive icon foreground: 108 dp at xxxhdpi = 432 px, the gauge inside the central 66 dp.
    write_png(OUT / "foreground-432.png", draw(432, False, scale=0.82, shift=(0.0, 47.0)))

    # Android: legacy launcher icons and the adaptive icon's foreground, one file per screen density
    res = pathlib.Path(__file__).resolve().parent.parent / "android" / "res"
    for dpi, legacy, fg in [("mdpi", 48, 108), ("hdpi", 72, 162), ("xhdpi", 96, 216), ("xxhdpi", 144, 324), ("xxxhdpi", 192, 432)]:
        d = res / f"mipmap-{dpi}"
        d.mkdir(parents=True, exist_ok=True)
        write_png(d / "ic_launcher.png", draw(legacy, True))
        write_png(d / "ic_launcher_foreground.png", draw(fg, False, scale=0.82, shift=(0.0, 47.0)))
    (res / "mipmap-anydpi-v26").mkdir(parents=True, exist_ok=True)
    (res / "mipmap-anydpi-v26" / "ic_launcher.xml").write_text(
        '<?xml version="1.0" encoding="utf-8"?>\n<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
        '    <background android:drawable="@color/ic_launcher_background"/>\n'
        '    <foreground android:drawable="@mipmap/ic_launcher_foreground"/>\n</adaptive-icon>\n')
    (res / "values").mkdir(parents=True, exist_ok=True)
    (res / "values" / "colors.xml").write_text('<?xml version="1.0" encoding="utf-8"?>\n<resources>\n    <color name="ic_launcher_background">#1E2229</color>\n</resources>\n')

    # Desktop: the window icon (embedded in the program), the macOS icon set and a Windows .ico
    write_png(OUT / "icon-256.png", draw(256, True))
    iconset = OUT / "AxonProgrammer.iconset"
    iconset.mkdir(exist_ok=True)
    for base in (16, 32, 128, 256, 512):
        write_png(iconset / f"icon_{base}x{base}.png", draw(base, True))
        write_png(iconset / f"icon_{base}x{base}@2x.png", draw(base * 2, True))
    entries = []
    for size in (16, 32, 48, 64, 128, 256):
        import io
        tmp = OUT / f"_ico{size}.png"
        write_png(tmp, draw(size, True))
        entries.append((size, tmp.read_bytes()))
        tmp.unlink()
    header = struct.pack("<HHH", 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    directory, blobs = b"", b""
    for size, data in entries:
        directory += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset + len(blobs))
        blobs += data
    (OUT / "icon.ico").write_bytes(header + directory + blobs)
    print("wrote", OUT)
