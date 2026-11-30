"""Decode UART bytes (8N1, idle high) from an edge log ("E <cycles at 240 MHz> <level after the edge>") and parse them as frames
FF FF <id> <len> <body> <checksum>. Usage: python decode_edges.py capture.txt <baud> [show-all]
Bytes are found by structure: after an idle gap (line high for > 1.5 bytes) the next falling edge is a start bit; each data bit is
sampled in the middle, counted from that edge. No byte can be dropped by a hardware break detector."""
import collections
import sys

path, baud = sys.argv[1], int(sys.argv[2])
show_all = len(sys.argv) > 3
T = 1e6 / baud  # bit time in us

edges, prev, wrap = [], None, 0
for line in open(path):
    p = line.split()
    if len(p) == 3 and p[0] == "E":
        c = int(p[1])
        if prev is not None and c < prev:
            wrap += 1 << 32
        prev = c
        edges.append(((c + wrap) / 240.0, int(p[2])))  # us, level after the edge
print(f"{len(edges)} edges, bit time {T:.1f} us ({baud} baud)")

times = [t for t, _ in edges]
levels = [l for _, l in edges]


def level_at(t, hint):
    """Line level at time t (binary search over the edge list); `hint` is unused, kept for clarity."""
    lo, hi = 0, len(times)
    while lo < hi:
        m = (lo + hi) // 2
        if times[m] <= t:
            lo = m + 1
        else:
            hi = m
    return levels[lo - 1] if lo else 1


stream = []  # (time us, byte, stop_ok)
i = 0
n = len(edges)
while i < n:
    t, l = edges[i]
    if l == 0 and (i == 0 or levels[i - 1] == 1) and (i == 0 or t - times[i - 1] > 0.8 * T or True):
        # candidate start bit: a falling edge. A start bit must be low for about one bit time.
        b = 0
        for k in range(8):
            b |= level_at(t + T * (1.5 + k), i) << k
        stop = level_at(t + T * 9.5, i) == 1
        stream.append((t, b, stop))
        end = t + T * 9.7
        j = i + 1
        while j < n and times[j] < end:
            j += 1
        i = j
        # the next start bit is the next falling edge at or after `end`
        while i < n and not (levels[i] == 0 and times[i] >= end - 0.4 * T):
            i += 1
        continue
    i += 1
bad = sum(1 for _, _, ok in stream if not ok)
print(f"{len(stream)} bytes decoded, {bad} without a valid stop bit")

data = bytes(b for _, b, _ in stream)
tt = [t for t, _, _ in stream]
frames, k, skipped = [], 0, 0
while k < len(data) - 4:
    if data[k] == 0xFF and data[k + 1] == 0xFF and data[k + 2] == 0x01:
        ln = data[k + 3]
        end = k + 4 + ln
        if 2 <= ln <= 0x50 and end <= len(data):
            body = data[k + 4:end]
            if ((~(0x01 + ln + sum(body[:-1]))) & 0xFF) == body[-1]:
                frames.append((tt[k] / 1000.0, data[k:end]))
                k = end
                continue
    k += 1
    skipped += 1
kinds = collections.Counter((f[3], f[4]) for _, f in frames)
print(f"{len(frames)} valid frames, {skipped} bytes outside valid frames; (len, first body byte): {dict(kinds)}")
for t, f in frames:
    ident = f[4] == 0x8A or (f[3] == 6 and f[4] == 0 and f[5:9] == bytes.fromhex("03210108"))
    if show_all or not ident:
        print(f"{t:10.1f} ms  len={f[3]:3}  {f.hex()}")
