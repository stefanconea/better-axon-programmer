"""Find the baud rate at which long frames survive. Steps the sniffer's two receivers through pairs of baud rates, records each
for a while, parses the byte stream by structure (FF FF 01 <len> body checksum) and counts the valid frames per body length.
Press Read in the app every ~2 s while this runs.  Usage: python sweep_baud.py COM11 [seconds per pair]"""
import collections
import sys
import time

import serial

port = sys.argv[1]
seconds = float(sys.argv[2]) if len(sys.argv) > 2 else 11
PAIRS = [(8700, 8850), (9000, 9200), (9300, 9450), (9600, 9750), (9900, 10050)]


def parse(rows, baud):
    stream = b"".join(d for d in rows)
    frames, i, skipped = [], 0, 0
    while i < len(stream) - 4:
        if stream[i] == 0xFF and stream[i + 1] == 0xFF and stream[i + 2] == 0x01:
            ln = stream[i + 3]
            end = i + 4 + ln
            if 2 <= ln <= 0x50 and end <= len(stream):
                body = stream[i + 4:end]
                if ((~(0x01 + ln + sum(body[:-1]))) & 0xFF) == body[-1]:
                    frames.append(stream[i:end])
                    i = end
                    continue
        i += 1
        skipped += 1
    return frames, skipped, len(stream)


with serial.Serial(port, 2000000, timeout=0.2) as s:
    for a, b in PAIRS:
        s.write(f"baud {a} {b}\n".encode())
        time.sleep(0.7)
        s.reset_input_buffer()
        t = time.time()
        got = {a: [], b: []}
        while time.time() - t < seconds:
            line = s.readline().decode(errors="replace").strip()
            if line.startswith("F "):
                p = line.split()
                if int(p[1]) in got:
                    got[int(p[1])].append(bytes.fromhex(p[4]))
        for baud in (a, b):
            frames, skipped, n = parse(got[baud], baud)
            by_len = collections.Counter(f[3] for f in frames)
            long_ok = by_len.get(0x3D, 0) + by_len.get(0x26, 0)
            print(f"{baud:6} baud: {n:5} bytes, {len(frames):3} valid frames, long replies (len 0x3D / 0x26): "
                  f"{by_len.get(0x3D, 0)} / {by_len.get(0x26, 0)}, other lengths {dict((k, v) for k, v in by_len.items() if k not in (0x3D, 0x26))}  <- {'GOOD' if long_ok else 'no long frames'}", flush=True)
print("done")
