#!/usr/bin/env python3
"""Replace the Servo Mode firmware's startup beep with a short rising melody, using the firmware's own tone routine.

How the stock beep works (read from the disassembly in firmware/disasm/, see firmware/mods/startup_sound/README.md):

  * At 0x0876 the firmware tests the "Startup beep" setting. If it is on, it runs the routine at 0x087E..0x08E4:
    twice, 300 calls of the tone routine at 0x1829, with a pause between the two groups.
  * The tone routine (0x1829) is a four-phase burst: state A (PWM3H=0xFB, P1=0x10) for N counts, rest (PWM3H=0x7F,
    P1=0), state B (PWM3H=0xFE, P1=0x20) for N counts, rest. N is the 16-bit value in R6:R7. The pitch is set by N alone.
  * Around every call the stock loop writes a pattern into the two registers 0xFB / 0xFC, bracketed by bit 0xDE.

This patch changes nothing about HOW the motor is driven. It keeps the tone routine and the register writes, and changes
only the values the stock code passes in: which N (pitch) and how many calls (length). The melody player lives in the
unused gap 0x1A08..0x1AEF; the only existing bytes it changes are the first six of the beep routine (a call into the
player, then a jump to where the stock beep would have ended).

    python3 tools/startup_sound.py <plaintext in.hex> <plaintext out.hex>

Input and output are the plaintext files of tools/sfm_decrypt.py / sfm_encrypt.py. Applies to the Servo Mode images
(MAX and MINI have the same code).
"""
from __future__ import annotations

import argparse
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from emu8051 import Cpu, SP  # noqa: E402

# ---- where things are in the Servo Mode images ----------------------------------------------------
HOOK = 0x087E  # first instruction of the beep routine: mov rb2r4,#2 / mov rb2r5,#0x58
HOOK_ORIGINAL = bytes.fromhex("751402751558")
BEEP_DONE = 0x0BB2  # where the stock beep jumps when it is finished
TONE = 0x1829  # one four-phase burst, half-period N in R6:R7
DELAY_MS = 0x195E  # wait about R7 milliseconds (R4..R6 are used)
PLAYER = 0x1A08  # free gap: nothing is stored in 0x1A08..0x1AEF in any vendor image
FREE_END = 0x1AEF  # the vendor's version string starts at 0x1AF0
STROBE = 0xDE  # the bit the stock beep clears and sets around its register writes

# ---- the model used to turn a pitch into N --------------------------------------------------------
FSYS_HZ = 16_000_000  # ASSUMPTION: one machine cycle = 1/16 MHz. Only the absolute pitch depends on it; the intervals do not.
LOOP_OVERHEAD_MC = 40  # the player's own instructions around each call (measured: see verify_startup_sound.py)
STOCK_N = 0xAB  # what the stock beep passes
MAX_DWELL_RATIO = 1.3  # no state is held longer than this times the stock beep holds it (N <= 1.3 * 0xAB)

# name, Hz, milliseconds. A rising arpeggio that lands and holds: G6 C7 E7 G7.
NOTES = [("G6", 1568.0, 70), ("C7", 2093.0, 70), ("E7", 2637.0, 70), ("G7", 3136.0, 200)]
GAP_MS = 6  # silence between notes (tone routine ends in the rest state)


def call_cycles(code: bytearray, n: int) -> int:
    """Machine cycles of one call of the REAL tone routine in `code` with N = n, measured in the emulator."""
    image = bytearray(code)
    image[0xFFF0:0xFFF3] = bytes([0x12, TONE >> 8, TONE & 0xFF])
    cpu = Cpu(image)
    cpu.sfr[SP - 0x80] = 0x60
    cpu.pc = 0xFFF0
    cpu.setreg(6, n >> 8)
    cpu.setreg(7, n & 0xFF)
    cpu.run_until(0xFFF3)
    return cpu.cycles


def n_for_pitch(code: bytearray, hz: float) -> int:
    """The N whose full cycle (call plus the player's overhead) is closest to one period of `hz`."""
    target = FSYS_HZ / hz - LOOP_OVERHEAD_MC
    a = call_cycles(code, 200) - call_cycles(code, 100)
    a /= 100  # cycles per unit of N (the call has four phases, so about 48)
    b = call_cycles(code, 100) - 100 * a
    return round((target - b) / a)


class Asm:
    """Just enough assembler for the player: bytes, labels, and short relative jumps."""

    def __init__(self, origin: int):
        self.origin, self.code, self.labels, self.fixups = origin, bytearray(), {}, []

    def here(self) -> int:
        return self.origin + len(self.code)

    def label(self, name: str) -> None:
        self.labels[name] = self.here()

    def raw(self, *b: int) -> None:
        self.code.extend(b)

    def rel(self, opcode: int, name: str) -> None:
        self.code.append(opcode)
        self.fixups.append((len(self.code), name))
        self.code.append(0)

    def call(self, target: int) -> None:
        self.raw(0x12, target >> 8, target & 0xFF)

    def finish(self) -> bytes:
        for pos, name in self.fixups:
            offset = self.labels[name] - (self.origin + pos + 1)
            assert -128 <= offset <= 127, f"jump to {name} is out of range ({offset})"
            self.code[pos] = offset & 0xFF
        return bytes(self.code)


def assemble_player(table_addr: int) -> bytes:
    a = Asm(PLAYER)
    a.raw(0x78, table_addr & 0xFF)  # mov r0,#low(table)
    a.raw(0x79, table_addr >> 8)  # mov r1,#high(table)
    a.raw(0x75, 0x14, 0x02)  # mov 14h,#2        pattern counter, as the stock beep starts it (0x0258)
    a.raw(0x75, 0x15, 0x58)  # mov 15h,#58h
    a.label("next")
    a.raw(0x89, 0x83)  # mov dph,r1
    a.raw(0x88, 0x82)  # mov dpl,r0
    a.raw(0xE4, 0x93, 0xFF)  # clr a / movc a,@a+dptr / mov r7,a       N low
    a.raw(0x74, 0x01, 0x93, 0xFE)  # mov a,#1 / movc / mov r6,a              N high
    a.raw(0x4F)  # orl a,r7
    a.rel(0x60, "done")  # jz done          (N = 0 ends the table)
    a.raw(0x74, 0x02, 0x93, 0xFB)  # mov a,#2 / movc / mov r3,a              calls low
    a.raw(0x74, 0x03, 0x93, 0xFA)  # mov a,#3 / movc / mov r2,a              calls high
    a.raw(0xE8, 0x24, 0x04, 0xF8)  # mov a,r0 / add a,#4 / mov r0,a          next table entry
    a.raw(0xE4, 0x39, 0xF9)  # clr a / addc a,r1 / mov r1,a
    a.label("cycle")
    a.call(TONE)  # one burst at this pitch (R6:R7 are left alone by the routine)
    a.raw(0xC2, STROBE)  # clr strobe              the stock loop's own register writes, unchanged
    a.raw(0xE5, 0x15, 0xF4, 0xF5, 0xFB)  # mov a,15h / cpl a / mov 0FBh,a
    a.raw(0xE5, 0x14, 0xF4, 0xF5, 0xFC)  # mov a,14h / cpl a / mov 0FCh,a
    a.raw(0xD2, STROBE)  # setb strobe
    a.raw(0xE5, 0x15, 0x15, 0x15)  # mov a,15h / dec 15h
    a.rel(0x70, "s1")  # jnz s1
    a.raw(0x15, 0x14)  # dec 14h
    a.label("s1")
    a.raw(0xD3, 0xE5, 0x15, 0x94, 0x2C, 0xE5, 0x14, 0x94, 0x01)  # the stock test: counter >= 0x012D ?
    a.rel(0x50, "s2")  # jnc s2           yes: keep going
    a.raw(0x75, 0x14, 0x02, 0x75, 0x15, 0x58)  # no: start the same pattern sequence again (0x0258)
    a.label("s2")
    a.raw(0xEB)  # mov a,r3
    a.rel(0x70, "s3")  # jnz s3
    a.raw(0x1A)  # dec r2
    a.label("s3")
    a.raw(0x1B, 0xEA, 0x4B)  # dec r3 / mov a,r2 / orl a,r3
    a.rel(0x70, "cycle")  # jnz cycle        more bursts at this pitch
    a.raw(0x7F, GAP_MS)  # mov r7,#gap
    a.call(DELAY_MS)  # silence between notes
    a.rel(0x80, "next")  # sjmp next
    a.label("done")
    a.raw(0x75, 0x14, 0x01, 0x75, 0x15, 0x2C)  # leave 14h/15h exactly as the stock beep leaves them
    a.raw(0x22)  # ret
    return a.finish()


def build_table(code: bytearray) -> tuple[bytes, list[tuple[str, float, int, int, int]]]:
    rows, table = [], bytearray()
    for name, hz, ms in NOTES:
        n = n_for_pitch(code, hz)
        calls = max(1, round(hz * ms / 1000))
        if n > STOCK_N * MAX_DWELL_RATIO:
            sys.exit(f"{name} ({hz:.0f} Hz) needs N={n}, longer than {MAX_DWELL_RATIO}x the stock beep's {STOCK_N}: refused")
        table += bytes([n & 0xFF, n >> 8, calls & 0xFF, calls >> 8])
        rows.append((name, hz, ms, n, calls))
    table += bytes([0, 0, 0, 0])
    return bytes(table), rows


# ---- Intel HEX handling: keep every original record exactly as it is ---------------------------------

def checksum(length: int, addr: int, rtype: int, data: bytes) -> int:
    return (-(length + (addr >> 8) + (addr & 0xFF) + rtype + sum(data))) & 0xFF


def record(addr: int, data: bytes) -> str:
    return f":{len(data):02X}{addr:04X}00{data.hex().upper()}{checksum(len(data), addr, 0, data):02X}"


def memory_image(lines: list[str]) -> dict[int, int]:
    mem: dict[int, int] = {}
    for line in lines:
        if line.startswith(":") and int(line[7:9], 16) == 0:
            n, addr = int(line[1:3], 16), int(line[3:7], 16)
            for i in range(n):
                mem[addr + i] = int(line[9 + 2 * i : 11 + 2 * i], 16)
    return mem


def apply(src: pathlib.Path, dst: pathlib.Path) -> list[tuple[str, float, int, int, int]]:
    lines = src.read_text(encoding="ascii").replace("\r\n", "\n").split("\n")
    mem = memory_image(lines)
    code = bytearray([0xFF] * 0x10000)
    for a, b in mem.items():
        code[a] = b

    if bytes(mem.get(HOOK + i, 0) for i in range(len(HOOK_ORIGINAL))) != HOOK_ORIGINAL:
        sys.exit(f"0x{HOOK:04X} does not hold the stock beep's first instructions: this is not a Servo Mode image")
    if any(PLAYER <= a <= FREE_END for a in mem):
        sys.exit(f"flash 0x{PLAYER:04X}..0x{FREE_END:04X} is not empty in this image: refusing to overwrite")

    table, rows = build_table(code)
    player_len = len(assemble_player(0))
    player = assemble_player(PLAYER + player_len)
    block = player + table
    if PLAYER + len(block) - 1 > FREE_END:
        sys.exit("the player does not fit in the free gap")

    hook_bytes = bytes([0x12, PLAYER >> 8, PLAYER & 0xFF, 0x02, BEEP_DONE >> 8, BEEP_DONE & 0xFF])  # lcall player / ljmp done
    patch = {HOOK + i: b for i, b in enumerate(hook_bytes)}

    out, eof = [], None
    for line in lines:
        if line.startswith(":") and int(line[7:9], 16) == 1:
            eof = len(out)
        if line.startswith(":") and int(line[7:9], 16) == 0:
            n, addr = int(line[1:3], 16), int(line[3:7], 16)
            data = bytearray(bytes.fromhex(line[9 : 9 + 2 * n]))
            touched = False
            for a, b in patch.items():
                if addr <= a < addr + n:
                    data[a - addr] = b
                    touched = True
            if touched:
                line = record(addr, bytes(data))
        out.append(line)
    if eof is None:
        sys.exit("no end-of-file record")
    new = [record(PLAYER + off, block[off : off + 16]) for off in range(0, len(block), 16)]
    out = out[:eof] + new + out[eof:]
    while out and out[-1] == "":
        out.pop()
    dst.write_text("\r\n".join(out), encoding="ascii")  # no extra newline after the zero padding: the .sfm block alignment depends on it
    return rows


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("input", type=pathlib.Path)
    ap.add_argument("output", type=pathlib.Path)
    args = ap.parse_args()
    rows = apply(args.input, args.output)
    print(f"{args.input.name} -> {args.output.name}: hook at 0x{HOOK:04X}, player at 0x{PLAYER:04X}")
    for name, hz, ms, n, calls in rows:
        print(f"  {name:>3}  {hz:6.0f} Hz (model)  N={n:3d}  {calls:4d} bursts  ~{ms} ms")


if __name__ == "__main__":
    main()
