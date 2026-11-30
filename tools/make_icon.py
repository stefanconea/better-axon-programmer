#!/usr/bin/env python3
"""Draws the app icon (the Travel gauge: green arc, tick marks, needle, two handles) with numpy and writes
assets/icon/icon-1024.png (full icon, rounded square) and assets/icon/foreground-432.png (just the gauge, for Android's
adaptive icon). Needs numpy only; every shape is an exact distance field, so the edges are anti-aliased.

    python3 tools/make_icon.py
"""
import pathlib
import struct
import zlib

import subprocess

import numpy as np

OUT = pathlib.Path(__file__).resolve().parent.parent / "assets" / "icon"


def write_png(path, rgba):
    h, w, _ = rgba.shape
    raw = b"".join(b"\x00" + rgba[y].tobytes() for y in range(h))
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


MARK = OUT / "qr-mark.png"  # the Quantum Robotics "Q" (atom and key), no text; cut from the logo pack, transparent


def load_mark(height):
    """The Q mark scaled to `height` pixels (ImageMagick does the resampling), as float RGBA 0..1 (straight alpha)."""
    info = subprocess.run(["magick", "identify", "-format", "%w %h", str(MARK)], capture_output=True, text=True, check=True).stdout.split()
    w0, h0 = int(info[0]), int(info[1])
    w = max(1, round(w0 * height / h0))
    raw = subprocess.run(["magick", str(MARK), "-filter", "Lanczos", "-resize", f"{w}x{height}!", "-depth", "8", "rgba:-"], capture_output=True, check=True).stdout
    return np.frombuffer(raw, np.uint8).reshape(height, w, 4).astype(float) / 255.0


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


def draw(size, with_background, mark_fraction=0.70, dial_scale=1.0):
    """The Quantum Robotics Q inside a dial (a green gauge arc with tick marks, open at the bottom).
    Laid out on a 1024 grid and scaled to `size`. `mark_fraction` is the Q's height as a share of the picture."""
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
        half, rad = 512.0, 230.0
        qx, qy = np.abs(px - 512) - (half - rad), np.abs(py - 512) - (half - rad)
        d = np.hypot(np.maximum(qx, 0), np.maximum(qy, 0)) + np.minimum(np.maximum(qx, qy), 0) - rad
        top, bottom = hexcolor("#323A45"), hexcolor("#14171C")
        t = (py / 1024.0)[..., None]
        cov = cover(d * k)[..., None]
        rgb = (top * (1 - t) + bottom * t) * cov
        alpha = cov

    # the dial, centred, scaled about the middle of the picture
    cx = cy = 512.0
    r = 408.0
    gx = (px - 512) / dial_scale + 512
    gy = (py - 512) / dial_scale + 512
    kk = k * dial_scale
    ang = np.degrees(np.arctan2(gy - cy, gx - cx))      # -180..180, 0 = right, 90 = down
    # open at the bottom: keep the arc from 120 degrees (lower left) over the top to 60 degrees (lower right)
    keep = np.minimum(ang - 120.0, 60.0 - ang)          # > 0 inside the gap (bottom)
    keep = np.where(ang >= 120.0, -1.0, np.where(ang <= 60.0, -1.0, 1.0))
    rr = np.hypot(gx - cx, gy - cy)
    ring = np.abs(rr - r) - 30
    arc = np.maximum(ring, np.where(keep > 0, 1e3, -1e3))
    paint(hexcolor("#2EA043"), cover(arc * kk))
    for i in range(0, 17):
        a = np.radians(120 + i * 18.75)                   # 120 .. 420 degrees = lower left, over the top, lower right
        big = i % 4 == 0
        p1 = (cx + (r + 52) * np.cos(a), cy + (r + 52) * np.sin(a))
        p2 = (cx + (r + (88 if big else 74)) * np.cos(a), cy + (r + (88 if big else 74)) * np.sin(a))
        paint(hexcolor("#9AA4B2"), cover((seg(gx, gy, p1, p2) - (8 if big else 5)) * kk))

    # the Q, centred
    h = max(1, round(size * mark_fraction))
    mark = load_mark(h)
    mh, mw = mark.shape[:2]
    x0, y0 = (size - mw) // 2, (size - mh) // 2 + round(size * 0.012)
    sub = np.zeros((size, size, 4))
    xs0, ys0 = max(x0, 0), max(y0, 0)
    xs1, ys1 = min(x0 + mw, size), min(y0 + mh, size)
    sub[ys0:ys1, xs0:xs1] = mark[ys0 - y0:ys1 - y0, xs0 - x0:xs1 - x0]
    a = sub[..., 3:4]
    rgb = sub[..., :3] * a + rgb * (1 - a)
    alpha = a + alpha * (1 - a)

    out = np.zeros((size, size, 4))
    out[..., :3] = np.where(alpha > 1e-6, rgb / np.maximum(alpha, 1e-6), 0)
    out[..., 3:4] = alpha
    return (np.clip(out, 0, 1) * 255 + 0.5).astype(np.uint8)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    full = draw(1024, True)
    write_png(OUT / "icon-1024.png", full)
    # Android adaptive icon foreground: 108 dp at xxxhdpi = 432 px, the gauge inside the central 66 dp.
    write_png(OUT / "foreground-432.png", draw(432, False, mark_fraction=0.50, dial_scale=0.56))

    # Android: legacy launcher icons and the adaptive icon's foreground, one file per screen density
    res = pathlib.Path(__file__).resolve().parent.parent / "android" / "res"
    for dpi, legacy, fg in [("mdpi", 48, 108), ("hdpi", 72, 162), ("xhdpi", 96, 216), ("xxhdpi", 144, 324), ("xxxhdpi", 192, 432)]:
        d = res / f"mipmap-{dpi}"
        d.mkdir(parents=True, exist_ok=True)
        write_png(d / "ic_launcher.png", draw(legacy, True))
        write_png(d / "ic_launcher_foreground.png", draw(fg, False, mark_fraction=0.50, dial_scale=0.56))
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
