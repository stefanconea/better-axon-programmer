"""Find the baud rate and decode UART bytes from a sniffer capture.  Usage: python analyze.py capture.txt [cpu_mhz]
Edge lines are "E <32-bit cycle count> <level after edge>". Bursts of short pulses are treated as serial data; the
slow 500..2500 us servo pulses are ignored for the baud estimate."""
import statistics
import sys

STD = [1200, 2400, 4800, 9600, 14400, 19200, 28800, 31250, 38400, 57600, 76800, 115200, 230400, 250000, 460800, 500000, 921600, 1000000]


def load(path, mhz):
    edges, prev, wrap = [], None, 0
    for line in open(path):
        p = line.split()
        if len(p) == 3 and p[0] == "E":
            c = int(p[1])
            if prev is not None and c < prev:
                wrap += 1 << 32
            prev = c
            edges.append(((c + wrap) / mhz, int(p[2])))   # microseconds, level after the edge
    return edges


def bit_time(edges):
    runs = [edges[i + 1][0] - edges[i][0] for i in range(len(edges) - 1)]
    short = sorted(r for r in runs if 1.5 < r < 300)
    if len(short) < 8:
        return None, runs
    base = short[0]
    cluster = [r for r in short if r < base * 1.25]
    return statistics.median(cluster), runs


def decode(edges, T, invert):
    """Yield (start_us, byte, stop_ok) for 8N1 LSB-first; idle level is high unless invert."""
    idle = 0 if invert else 1
    times = [t for t, _ in edges]
    levels = [l for _, l in edges]

    def level_at(t):
        lo, hi = 0, len(times)
        while lo < hi:
            m = (lo + hi) // 2
            if times[m] <= t:
                lo = m + 1
            else:
                hi = m
        return levels[lo - 1] if lo else idle

    out, i = [], 0
    while i < len(edges):
        t, l = edges[i]
        if l != idle:                       # start bit begins here
            b = 0
            for k in range(8):
                v = level_at(t + T * (1.5 + k))
                b |= (v if not invert else 1 - v) << k   # logical bit: the line level, or its inverse
            stop = level_at(t + T * 9.5) == idle
            out.append((t, b, stop))
            end = t + T * 9.5
            while i < len(edges) and edges[i][0] < end:
                i += 1
            continue
        i += 1
    return out


def main():
    path = sys.argv[1]
    mhz = float(sys.argv[2]) if len(sys.argv) > 2 else 240.0
    edges = load(path, mhz)
    print(f"{len(edges)} edges")
    if len(edges) < 10:
        print("not enough edges")
        return
    T, runs = bit_time(edges)
    if T is None:
        print("no short pulses found: no serial burst in this capture (only slow servo pulses?)")
        return
    baud = 1e6 / T
    near = min(STD, key=lambda b: abs(b - baud))
    print(f"shortest pulse cluster {T:.2f} us -> about {baud:.0f} baud (nearest standard: {near})")
    for invert in (False, True):
        for useT in (1e6 / near,):
            bytes_ = decode(edges, useT, invert)
            ok = sum(1 for _, _, s in bytes_ if s)
            print(f"\n{'inverted' if invert else 'normal'} polarity at {near} baud: {ok}/{len(bytes_)} bytes with a valid stop bit")
            if bytes_ and ok / len(bytes_) > 0.8:
                frame, last = [], None
                for t, b, s in bytes_:
                    if last is not None and t - last > useT * 30 and frame:
                        print(" ".join(f"{x:02x}" for x in frame))
                        frame = []
                    frame.append(b)
                    last = t
                if frame:
                    print(" ".join(f"{x:02x}" for x in frame))


main()
