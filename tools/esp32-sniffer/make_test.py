# synthetic capture: idle-high 8N1 at 38400 baud, two frames, plus a slow servo pulse
import random
BAUD, MHZ = 38400, 240.0
T = 1e6 / BAUD
ev, t, lvl = [], 1000.0, 1
def edge(time, l):
    global lvl
    if l != lvl:
        ev.append((time, l)); lvl = l
def send(bs, t0):
    t = t0
    for b in bs:
        edge(t, 0)
        for k in range(8):
            edge(t + T * (1 + k), (b >> k) & 1)
        edge(t + T * 9, 1)
        t += T * 10
    return t
edge(500, 0); edge(500 + 1500, 1)                    # one 1500 us servo pulse
t = send([0x06, 0x00, 0x34, 0x11, 0x22, 0x08], 20000)
t = send([0x04, 0x8A, 0x00, 0x00, 0x04], t + 3000)
with open("test_capture.txt", "w") as f:
    for tm, l in ev:
        f.write(f"E {int(tm * MHZ) & 0xFFFFFFFF} {l}\n")
