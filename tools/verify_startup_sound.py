#!/usr/bin/env python3
"""Runs the stock startup beep and a patched one in the 8051 emulator and checks the patch stays inside what the stock
beep already does to the motor: the same drive states, the same register patterns, no state held much longer, no other
register touched, the same state left behind. Exits with an error if any check fails.

    python3 tools/verify_startup_sound.py <stock plaintext .hex> <patched plaintext .hex> ["notes" [scale %]]

With no notes the original G6 C7 E7 G7 melody is expected.

Timing is in classic 8051 machine cycles (see emu8051.py); Hz are a model that assumes 16 MHz. Ratios are exact.
"""
from __future__ import annotations

import os
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from emu8051 import ACC, B, DPH, DPL, PSW, SP, Cpu, load_hex  # noqa: E402
from startup_sound import BEEP_DONE, FSYS_HZ, HOOK, MAX_DWELL_RATIO, NOTES as DEFAULT_NOTES  # noqa: E402

SEMITONES = {'C': 0, 'D': 2, 'E': 4, 'F': 5, 'G': 7, 'A': 9, 'B': 11}


def parse_notes(text: str, scale: float = 1.0) -> list[tuple[str, float, int]]:
    """'G6:70 C7:70 r:40' -> [(name, Hz, ms)] (rests are left out: they make no sound)."""
    out, rested = [], False
    for tok in text.replace(',', ' ').split():
        name, ms = tok.split(':')
        if name.lower() == 'r':
            rested = True
            continue
        midi = 12 * (int(name.lstrip('ABCDEFGabcdefg#b')) + 1) + SEMITONES[name[0].upper()] + (1 if '#' in name else -1 if name[1:2] == 'b' else 0)
        hz = 440.0 * 2 ** ((midi - 69) / 12) * scale
        if out and out[-1][1] == hz and not rested:
            out[-1] = (name, hz, out[-1][2] + int(ms))  # the same pitch twice in a row is one run of bursts in the trace
        else:
            out.append((name, hz, int(ms)))
        rested = False
    return out


NOTES = DEFAULT_NOTES

P1, PWM3H, PMEN, PMD, STROBE = 0x90, 0xD5, 0xFB, 0xFC, 0xDE
BOOKKEEPING = {ACC, B, PSW, SP, DPL, DPH}  # registers of the CPU itself, not outputs
MAX_TOTAL_RATIO = 3.0  # total time the motor is driven, patched / stock


def run(path: str) -> Cpu:
    cpu = Cpu(load_hex(path), watch=tuple(range(0x80, 0x100)) + (STROBE,))
    cpu.sfr[SP - 0x80] = 0x60
    cpu.pc = HOOK
    cpu.run_until(BEEP_DONE, max_cycles=2_000_000_000)
    return cpu


class Report:
    def __init__(self, cpu: Cpu):
        self.cpu = cpu
        events = cpu.trace
        self.hardware = {a for (_, k, a, _) in events if k == "sfr" and a not in BOOKKEEPING}
        self.p1 = [(t, v) for (t, k, a, v) in events if k == "sfr" and a == P1]
        self.pwm = [v for (_, k, a, v) in events if k == "sfr" and a == PWM3H]
        pmen = [v for (_, k, a, v) in events if k == "sfr" and a == PMEN]
        pmd = [v for (_, k, a, v) in events if k == "sfr" and a == PMD]
        self.patterns = set(zip(pmen, pmd))
        # burst starts: P1 becomes 0x10 (state A of the tone routine)
        self.starts = [t for (t, v) in self.p1 if v == 0x10]
        # how long each non-zero drive state is held
        self.dwells = [t1 - t0 for (t0, v), (t1, _) in zip(self.p1, self.p1[1:]) if v != 0]
        self.driven = sum(self.dwells)

    def groups(self) -> list[tuple[int, int]]:
        """(number of bursts, cycles per burst) for each run of bursts at one pitch."""
        gaps = [b - a for a, b in zip(self.starts, self.starts[1:])]
        out: list[list[int]] = []
        for g in gaps:
            if out and abs(out[-1][1] - g) <= 40:
                out[-1][0] += 1
            elif out and g > 2 * out[-1][1]:
                continue  # the silence between two groups
            else:
                out.append([1, g])
        return [(c + 1, p) for c, p in out]


def main() -> int:
    global NOTES
    if len(sys.argv) not in (3, 4, 5):
        print(__doc__)
        return 2
    if len(sys.argv) >= 4:
        NOTES = parse_notes(sys.argv[3], float(sys.argv[4]) / 100 if len(sys.argv) == 5 else 1.0)
    stock, patched = Report(run(sys.argv[1])), Report(run(sys.argv[2]))
    problems: list[str] = []

    print("STOCK beep (model, classic cycles @ 16 MHz):")
    for count, period in stock.groups():
        print(f"  {count:4d} bursts, {period} cycles each = {FSYS_HZ / period:7.0f} Hz, {count * period / FSYS_HZ * 1000:6.1f} ms")
    print(f"  one state is held {max(stock.dwells) / FSYS_HZ * 1e6:.0f} us; motor driven {stock.driven / FSYS_HZ * 1000:.0f} ms in total")
    print("PATCHED startup sound:")
    groups = patched.groups()
    for count, period in groups:
        print(f"  {count:4d} bursts, {period} cycles each = {FSYS_HZ / period:7.0f} Hz, {count * period / FSYS_HZ * 1000:6.1f} ms")
    print(f"  one state is held at most {max(patched.dwells) / FSYS_HZ * 1e6:.0f} us; motor driven {patched.driven / FSYS_HZ * 1000:.0f} ms in total")

    def check(ok: bool, what: str) -> None:
        print(("  ok   " if ok else "  FAIL ") + what)
        if not ok:
            problems.append(what)

    print("checks:")
    check(patched.cpu.pc == BEEP_DONE and patched.cpu.sfr[SP - 0x80] == stock.cpu.sfr[SP - 0x80], "reaches the stock exit with the stack as the stock beep leaves it")
    check(patched.hardware <= stock.hardware, f"touches only the registers the stock beep touches ({sorted(hex(a) for a in patched.hardware)})")
    check({v for _, v in patched.p1} <= {v for _, v in stock.p1}, "P1 only takes values the stock beep gives it")
    check(set(patched.pwm) <= set(stock.pwm), "PWM3H only takes values the stock beep gives it")
    check(patched.patterns <= stock.patterns, f"every FB/FC register pattern is one the stock beep writes ({len(patched.patterns)} of {len(stock.patterns)})")
    check(max(patched.dwells) <= MAX_DWELL_RATIO * max(stock.dwells) + 1, f"no state is held more than {MAX_DWELL_RATIO}x as long as in the stock beep")
    if os.environ.get("ALLOW_LONG"):
        print(f"  note  the motor is driven {patched.driven / stock.driven:.1f}x as long as in the stock beep (ALLOW_LONG: not a failure)")
    else:
        check(patched.driven <= MAX_TOTAL_RATIO * stock.driven, f"the motor is driven at most {MAX_TOTAL_RATIO}x as long as in the stock beep ({patched.driven / stock.driven:.2f}x)")
    check(patched.cpu.iram[0x14:0x16] == stock.cpu.iram[0x14:0x16], "leaves the two counters 14h/15h as the stock beep leaves them")
    check(len(groups) == len(NOTES), f"plays {len(NOTES)} notes ({len(groups)} found)")
    for (name, hz, _ms), (_count, period) in zip(NOTES, groups):
        got = FSYS_HZ / period
        check(abs(got - hz) / hz < 0.02, f"{name}: wanted {hz:.0f} Hz, the model gives {got:.0f} Hz")

    if problems:
        print(f"\n{len(problems)} check(s) FAILED")
        return 1
    print("\nall checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
