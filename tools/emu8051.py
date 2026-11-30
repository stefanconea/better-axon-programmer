#!/usr/bin/env python3
"""A small 8051 emulator, enough to run the servo firmware's startup-sound code and measure what it does.

It runs the real firmware bytes from an Intel-HEX file and records every write to the special-function registers (SFRs)
and every change of the bit-addressed strobe, each with a cycle count. It does NOT emulate peripherals, timers or
interrupts, and it counts *classic 8051 machine cycles* (MOV A,#d = 1, LJMP = 2, MOVC = 2, ...). The servo's chip is
a faster core, so absolute times from this tool are only a model; counts, order, values and RATIOS between two runs are
exact. Use it to compare a patched routine with the stock one, not to claim a pitch in Hz.

    python3 tools/emu8051.py --selftest
"""
from __future__ import annotations

import sys

ACC, B, PSW, SP, DPL, DPH = 0xE0, 0xF0, 0xD0, 0x81, 0x82, 0x83


def load_hex(path: str) -> bytearray:
    """Intel-HEX file (only ':' lines; @ and $ lines of a plaintext .sfm are ignored) into a 64K code image."""
    code = bytearray([0xFF] * 0x10000)
    for line in open(path, encoding="ascii", errors="ignore"):
        line = line.strip()
        if not line.startswith(":"):
            continue
        n, addr, rec = int(line[1:3], 16), int(line[3:7], 16), int(line[7:9], 16)
        if rec == 0:
            for i in range(n):
                code[addr + i] = int(line[9 + 2 * i : 11 + 2 * i], 16)
    return code


class Stop(Exception):
    pass


class Cpu:
    def __init__(self, code: bytearray, watch: tuple[int, ...] = ()):
        self.code = code
        self.iram = bytearray(256)
        self.sfr = bytearray(128)  # index = address - 0x80
        self.xram = bytearray(0x10000)
        self.pc = 0
        self.cycles = 0
        self.sfr[SP - 0x80] = 0x07
        self.watch = set(watch)  # SFR addresses whose writes are recorded
        self.trace: list[tuple[int, str, int, int]] = []  # (cycle, kind, address, value)

    # ---- memory ---------------------------------------------------------------------------
    def rd(self, a: int) -> int:
        if a < 0x80:
            return self.iram[a]
        if a == PSW:
            return (self.sfr[PSW - 0x80] & 0xFE) | (bin(self.sfr[ACC - 0x80]).count("1") & 1)
        return self.sfr[a - 0x80]

    def wr(self, a: int, v: int) -> None:
        v &= 0xFF
        if a < 0x80:
            self.iram[a] = v
        else:
            self.sfr[a - 0x80] = v
            if a in self.watch:
                self.trace.append((self.cycles, "sfr", a, v))

    def ri(self, n: int) -> int:  # contents of R0/R1 as an address
        return self.reg(n)

    def reg(self, n: int) -> int:
        return self.iram[((self.rd(PSW) >> 3) & 3) * 8 + n]

    def setreg(self, n: int, v: int) -> None:
        self.iram[((self.rd(PSW) >> 3) & 3) * 8 + n] = v & 0xFF

    @property
    def a(self) -> int:
        return self.sfr[ACC - 0x80]

    @a.setter
    def a(self, v: int) -> None:
        self.sfr[ACC - 0x80] = v & 0xFF

    @property
    def dptr(self) -> int:
        return (self.sfr[DPH - 0x80] << 8) | self.sfr[DPL - 0x80]

    @dptr.setter
    def dptr(self, v: int) -> None:
        v &= 0xFFFF
        self.sfr[DPH - 0x80], self.sfr[DPL - 0x80] = v >> 8, v & 0xFF

    @property
    def cy(self) -> int:
        return (self.sfr[PSW - 0x80] >> 7) & 1

    @cy.setter
    def cy(self, v: int) -> None:
        self.sfr[PSW - 0x80] = (self.sfr[PSW - 0x80] & 0x7F) | ((1 if v else 0) << 7)

    # ---- bits -----------------------------------------------------------------------------
    def bit_loc(self, b: int) -> tuple[int, int]:
        return (0x20 + (b >> 3), b & 7) if b < 0x80 else (b & 0xF8, b & 7)

    def getbit(self, b: int) -> int:
        byte, n = self.bit_loc(b)
        return (self.rd(byte) >> n) & 1

    def putbit(self, b: int, v: int) -> None:
        byte, n = self.bit_loc(b)
        old = self.rd(byte)
        new = (old | (1 << n)) if v else (old & ~(1 << n))
        if byte < 0x80:
            self.iram[byte] = new
        else:
            self.sfr[byte - 0x80] = new & 0xFF
            if b in self.watch:
                self.trace.append((self.cycles, "bit", b, 1 if v else 0))
            if byte in self.watch:
                self.trace.append((self.cycles, "sfr", byte, new & 0xFF))

    # ---- stack ----------------------------------------------------------------------------
    def push(self, v: int) -> None:
        sp = (self.sfr[SP - 0x80] + 1) & 0xFF
        self.sfr[SP - 0x80] = sp
        self.iram[sp] = v & 0xFF

    def pop(self) -> int:
        sp = self.sfr[SP - 0x80]
        v = self.iram[sp]
        self.sfr[SP - 0x80] = (sp - 1) & 0xFF
        return v

    # ---- fetch ----------------------------------------------------------------------------
    def f(self) -> int:
        v = self.code[self.pc]
        self.pc = (self.pc + 1) & 0xFFFF
        return v

    def rel(self) -> int:
        r = self.f()
        return r - 256 if r > 127 else r

    def jump(self, r: int) -> None:
        self.pc = (self.pc + r) & 0xFFFF

    # ---- alu ------------------------------------------------------------------------------
    def add(self, x: int, carry: int = 0) -> None:
        a = self.a
        res = a + x + carry
        ac = ((a & 0xF) + (x & 0xF) + carry) > 0xF
        ov = (~(a ^ x) & (a ^ res)) & 0x80 != 0
        psw = self.sfr[PSW - 0x80] & ~0xC4
        self.sfr[PSW - 0x80] = psw | (0x80 if res > 0xFF else 0) | (0x40 if ac else 0) | (0x04 if ov else 0)
        self.a = res

    def subb(self, x: int) -> None:
        a, c = self.a, self.cy
        res = a - x - c
        ac = ((a & 0xF) - (x & 0xF) - c) < 0
        ov = ((a ^ x) & (a ^ res)) & 0x80 != 0
        psw = self.sfr[PSW - 0x80] & ~0xC4
        self.sfr[PSW - 0x80] = psw | (0x80 if res < 0 else 0) | (0x40 if ac else 0) | (0x04 if ov else 0)
        self.a = res

    def operand(self, lo: int) -> int:
        """The source of the 'A, ...' group: 4 = #imm, 5 = direct, 6/7 = @Ri, 8..F = Rn."""
        if lo == 4:
            return self.f()
        if lo == 5:
            return self.rd(self.f())
        if lo in (6, 7):
            return self.iram[self.ri(lo - 6)]
        return self.reg(lo - 8)

    # ---- one instruction ------------------------------------------------------------------
    def step(self) -> None:
        pc0 = self.pc
        op = self.f()
        hi, lo = op >> 4, op & 0xF
        cyc = 1

        if op == 0x00:
            pass
        elif op & 0x1F == 0x01:  # AJMP
            lo8 = self.f()
            self.pc = (self.pc & 0xF800) | ((op >> 5) << 8) | lo8
            cyc = 2
        elif op & 0x1F == 0x11:  # ACALL
            lo8 = self.f()
            self.push(self.pc & 0xFF)
            self.push(self.pc >> 8)
            self.pc = (self.pc & 0xF800) | ((op >> 5) << 8) | lo8
            cyc = 2
        elif op == 0x02:
            h, l = self.f(), self.f()
            self.pc = (h << 8) | l
            cyc = 2
        elif op == 0x12:
            h, l = self.f(), self.f()
            self.push(self.pc & 0xFF)
            self.push(self.pc >> 8)
            self.pc = (h << 8) | l
            cyc = 2
        elif op in (0x22, 0x32):
            h = self.pop()
            l = self.pop()
            self.pc = (h << 8) | l
            cyc = 2
        elif op == 0x03:
            self.a = ((self.a >> 1) | (self.a << 7)) & 0xFF
        elif op == 0x13:
            c = self.cy
            self.cy = self.a & 1
            self.a = (self.a >> 1) | (c << 7)
        elif op == 0x23:
            self.a = ((self.a << 1) | (self.a >> 7)) & 0xFF
        elif op == 0x33:
            c = self.cy
            self.cy = self.a >> 7
            self.a = ((self.a << 1) | c) & 0xFF
        elif hi == 0x0 and lo >= 4:  # INC
            if lo == 4:
                self.a = self.a + 1
            elif lo == 5:
                d = self.f()
                self.wr(d, self.rd(d) + 1)
                cyc = 1
            elif lo in (6, 7):
                r = self.ri(lo - 6)
                self.iram[r] = (self.iram[r] + 1) & 0xFF
            else:
                self.setreg(lo - 8, self.reg(lo - 8) + 1)
        elif hi == 0x1 and lo >= 4:  # DEC
            if lo == 4:
                self.a = self.a - 1
            elif lo == 5:
                d = self.f()
                self.wr(d, self.rd(d) - 1)
            elif lo in (6, 7):
                r = self.ri(lo - 6)
                self.iram[r] = (self.iram[r] - 1) & 0xFF
            else:
                self.setreg(lo - 8, self.reg(lo - 8) - 1)
        elif op == 0x10:  # JBC
            b, r = self.f(), self.rel()
            if self.getbit(b):
                self.putbit(b, 0)
                self.jump(r)
            cyc = 2
        elif op == 0x20:
            b, r = self.f(), self.rel()
            if self.getbit(b):
                self.jump(r)
            cyc = 2
        elif op == 0x30:
            b, r = self.f(), self.rel()
            if not self.getbit(b):
                self.jump(r)
            cyc = 2
        elif op in (0x40, 0x50, 0x60, 0x70, 0x80):
            r = self.rel()
            take = {0x40: self.cy == 1, 0x50: self.cy == 0, 0x60: self.a == 0, 0x70: self.a != 0, 0x80: True}[op]
            if take:
                self.jump(r)
            cyc = 2
        elif hi in (0x2, 0x3, 0x9) and lo >= 4:  # ADD / ADDC / SUBB
            x = self.operand(lo)
            if hi == 0x2:
                self.add(x)
            elif hi == 0x3:
                self.add(x, self.cy)
            else:
                self.subb(x)
        elif hi in (0x4, 0x5, 0x6) and lo >= 4:  # ORL / ANL / XRL  A,x
            x = self.operand(lo)
            self.a = {0x4: self.a | x, 0x5: self.a & x, 0x6: self.a ^ x}[hi]
        elif hi in (0x4, 0x5, 0x6) and lo in (2, 3):  # ORL/ANL/XRL  direct,A  /  direct,#imm
            d = self.f()
            x = self.a if lo == 2 else self.f()
            cur = self.rd(d)
            self.wr(d, {0x4: cur | x, 0x5: cur & x, 0x6: cur ^ x}[hi])
            cyc = 1 if lo == 2 else 2
        elif op == 0x72:
            b = self.f()
            self.cy = self.cy | self.getbit(b)
            cyc = 2
        elif op == 0x82:
            b = self.f()
            self.cy = self.cy & self.getbit(b)
            cyc = 2
        elif op == 0xA0:
            b = self.f()
            self.cy = self.cy | (1 - self.getbit(b))
            cyc = 2
        elif op == 0xB0:
            b = self.f()
            self.cy = self.cy & (1 - self.getbit(b))
            cyc = 2
        elif op == 0x73:
            self.pc = (self.dptr + self.a) & 0xFFFF
            cyc = 2
        elif op == 0x83:
            self.a = self.code[(self.pc + self.a) & 0xFFFF]
            cyc = 2
        elif op == 0x93:
            self.a = self.code[(self.dptr + self.a) & 0xFFFF]
            cyc = 2
        elif op == 0x74:
            self.a = self.f()
        elif op == 0x75:
            d = self.f()
            self.wr(d, self.f())
            cyc = 2
        elif op in (0x76, 0x77):
            self.iram[self.ri(lo - 6)] = self.f()
        elif 0x78 <= op <= 0x7F:
            self.setreg(lo - 8, self.f())
        elif op == 0x85:  # MOV direct,direct  (encoded: source first)
            src, dst = self.f(), self.f()
            self.wr(dst, self.rd(src))
            cyc = 2
        elif op in (0x86, 0x87):
            d = self.f()
            self.wr(d, self.iram[self.ri(lo - 6)])
            cyc = 2
        elif 0x88 <= op <= 0x8F:
            d = self.f()
            self.wr(d, self.reg(lo - 8))
            cyc = 2
        elif op == 0x90:
            h, l = self.f(), self.f()
            self.dptr = (h << 8) | l
            cyc = 2
        elif op == 0x92:
            b = self.f()
            self.putbit(b, self.cy)
            cyc = 2
        elif op == 0xA2:
            self.cy = self.getbit(self.f())
        elif op == 0xA3:
            self.dptr = self.dptr + 1
            cyc = 2
        elif op in (0xA6, 0xA7):
            d = self.f()
            self.iram[self.ri(lo - 6)] = self.rd(d)
            cyc = 2
        elif 0xA8 <= op <= 0xAF:
            d = self.f()
            self.setreg(lo - 8, self.rd(d))
            cyc = 2
        elif op == 0xB2:
            b = self.f()
            self.putbit(b, 1 - self.getbit(b))
        elif op == 0xB3:
            self.cy = 1 - self.cy
        elif op == 0xC2:
            self.putbit(self.f(), 0)
        elif op == 0xC3:
            self.cy = 0
        elif op == 0xD2:
            self.putbit(self.f(), 1)
        elif op == 0xD3:
            self.cy = 1
        elif op in (0xB4, 0xB5, 0xB6, 0xB7) or 0xB8 <= op <= 0xBF:  # CJNE
            if op == 0xB4:
                x, y = self.a, self.f()
            elif op == 0xB5:
                x, y = self.a, self.rd(self.f())
            elif op in (0xB6, 0xB7):
                x, y = self.iram[self.ri(lo - 6)], self.f()
            else:
                x, y = self.reg(lo - 8), self.f()
            r = self.rel()
            self.cy = 1 if x < y else 0
            if x != y:
                self.jump(r)
            cyc = 2
        elif op == 0xC0:
            self.push(self.rd(self.f()))
            cyc = 2
        elif op == 0xD0:
            self.wr(self.f(), self.pop())
            cyc = 2
        elif op == 0xC4:
            self.a = ((self.a << 4) | (self.a >> 4)) & 0xFF
        elif op == 0xC5:
            d = self.f()
            t = self.rd(d)
            self.wr(d, self.a)
            self.a = t
        elif op in (0xC6, 0xC7):
            r = self.ri(lo - 6)
            self.iram[r], self.a = self.a, self.iram[r]
        elif 0xC8 <= op <= 0xCF:
            t = self.reg(lo - 8)
            self.setreg(lo - 8, self.a)
            self.a = t
        elif op == 0xD5:  # DJNZ direct
            d, r = self.f(), self.rel()
            v = (self.rd(d) - 1) & 0xFF
            self.wr(d, v)
            if v:
                self.jump(r)
            cyc = 2
        elif 0xD8 <= op <= 0xDF:  # DJNZ Rn
            r = self.rel()
            v = (self.reg(lo - 8) - 1) & 0xFF
            self.setreg(lo - 8, v)
            if v:
                self.jump(r)
            cyc = 2
        elif op == 0xE0:
            self.a = self.xram[self.dptr]
            cyc = 2
        elif op == 0xF0:
            self.xram[self.dptr] = self.a
            cyc = 2
        elif op == 0xE4:
            self.a = 0
        elif op == 0xE5:
            self.a = self.rd(self.f())
        elif op in (0xE6, 0xE7):
            self.a = self.iram[self.ri(lo - 6)]
        elif 0xE8 <= op <= 0xEF:
            self.a = self.reg(lo - 8)
        elif op == 0xF4:
            self.a = ~self.a
        elif op == 0xF5:
            self.wr(self.f(), self.a)
        elif op in (0xF6, 0xF7):
            self.iram[self.ri(lo - 6)] = self.a
        elif 0xF8 <= op <= 0xFF:
            self.setreg(lo - 8, self.a)
        else:
            raise NotImplementedError(f"opcode 0x{op:02X} at 0x{pc0:04X} is not emulated")
        self.cycles += cyc

    def run_until(self, stop_pc: int, max_cycles: int = 50_000_000) -> None:
        start = self.cycles
        while self.pc != stop_pc:
            if self.cycles - start > max_cycles:
                raise Stop(f"did not reach 0x{stop_pc:04X} within {max_cycles} cycles (pc=0x{self.pc:04X})")
            self.step()


# ---- self test ---------------------------------------------------------------------------------

def _selftest() -> None:
    def run(program: bytes) -> Cpu:
        code = bytearray([0] * 0x10000)
        code[: len(program)] = program
        cpu = Cpu(code, watch=(0x90,))
        end = len(program)
        while cpu.pc < end:
            cpu.step()
        return cpu

    # arithmetic and flags: 0xFF + 1 -> 0 with carry; 0x10 - 0x20 -> 0xF0 with borrow
    c = run(bytes([0x74, 0xFF, 0x24, 0x01]))
    assert (c.a, c.cy) == (0, 1)
    c = run(bytes([0x74, 0x10, 0xC3, 0x94, 0x20]))
    assert (c.a, c.cy) == (0xF0, 1)
    # DJNZ loop: R7 = 5, count iterations in A  (clr a; mov r7,#5; loop: inc a; djnz r7,loop)
    c = run(bytes([0xE4, 0x7F, 0x05, 0x04, 0xDF, 0xFD]))
    assert c.a == 5 and c.reg(7) == 0
    # cycle counts: MOV A,#d (1) + MOV dir,#d (2) + SJMP (2) = 5; a write is stamped with the cycle count at the START
    # of the instruction that makes it
    c = run(bytes([0x74, 0x01, 0x75, 0x90, 0x55, 0x80, 0x00]))
    assert c.cycles == 5 and c.trace == [(1, "sfr", 0x90, 0x55)], (c.cycles, c.trace)
    # MOVC A,@A+DPTR and MOV direct,A
    code = bytearray([0] * 0x10000)
    prog = bytes([0x90, 0x00, 0x20, 0xE4, 0x93, 0xF5, 0x90])
    code[: len(prog)] = prog
    code[0x20] = 0xAB
    c = Cpu(code, watch=(0x90,))
    while c.pc < len(prog):
        c.step()
    assert c.rd(0x90) == 0xAB
    # LCALL / RET and the stack: call a routine that sets A=0x11, return, then A=0x55
    c = run(bytes([0x12, 0x00, 0x07, 0x74, 0x55, 0x80, 0x03, 0x74, 0x11, 0x22]))
    assert c.a == 0x55 and c.sfr[SP - 0x80] == 0x07, (hex(c.a), c.sfr[SP - 0x80])
    # CJNE sets carry when the first operand is smaller; INC wraps; 16-bit style count with INC/CJNE
    c = run(bytes([0x74, 0x05, 0xB4, 0x09, 0x00]))
    assert c.cy == 1
    c = run(bytes([0x74, 0xFF, 0x04]))
    assert c.a == 0
    # register bank select through PSW: RS0 set -> R0 is IRAM 0x08
    c = run(bytes([0x75, 0xD0, 0x08, 0x78, 0x42]))
    assert c.iram[0x08] == 0x42
    # bit instructions: SETB / CLR / CPL on a bit-addressable RAM bit and on an SFR bit (P1.4 = 0x94)
    c = run(bytes([0xD2, 0x05, 0xB2, 0x05, 0xB2, 0x05]))
    assert c.iram[0x20] == 0x20
    c = run(bytes([0xD2, 0x94]))
    assert c.trace and c.trace[-1][2:] == (0x90, 0x10)
    print("emu8051 self test: ok")


if __name__ == "__main__":
    if "--selftest" in sys.argv:
        _selftest()
    else:
        print(__doc__)
