#!/usr/bin/env python3
"""Add a startup jingle to an Axon MK2 firmware plaintext image.

Inserts a short original 5-note triumph chime (~1.0 s) that plays through
the motor coil before the main control loop starts. See
firmware/mods/startup_jingle/README.md for the walk-through and
firmware/mods/startup_jingle/jingle.a51 for the readable assembly source.

This patcher is a conservative **overlay**: every original Intel-HEX
record in the input file is preserved at its original address and
length, and only records whose data bytes are part of the patch are
modified (same address, same length, new data + recomputed checksum).
New code / data regions are emitted as additional records inserted
immediately before the EOF record. The stock Axon flasher's wire
protocol is sensitive to record layout, so we don't re-align or
re-chunk anything.
"""
from __future__ import annotations

import argparse
import pathlib
import sys

# ---------------------------------------------------------------------------
# Patch bytes
# ---------------------------------------------------------------------------

# Stock main entry — same on every MK2 variant (`CLR A; MOV P1, A; LCALL
# X1513` is the canonical main-start sequence we saw in the decompile).
STOCK_MAIN = 0x0476

# Where our jingle code lives. The 232-byte gap at 0x1A08..0x1AEF (between
# the end of the application reset handler and the start of the version
# string) is inside the $1A00 erase sector and below the stock flasher's
# address refusal threshold at 0x1C5F.
JINGLE_HOOK = 0x1A08

# We patch the FIRST THREE BYTES OF MAIN with a LCALL to the jingle.
# Rationale: the earlier attempt patched the LJMP at the end of the reset
# handler (0x1A05 for Servo, 0x143C for CR). The flash wrote those bytes
# correctly (verified byte-level), but the chip booted straight to the
# default sound anyway — meaning the N76E003 doesn't actually traverse
# that LJMP on power-up (likely a factory vector shim in APROM 0x0000..0x03FF
# jumps directly to main at 0x0476 instead of routing through 0x0400 ->
# 0x19F6/0x142D). Patching 0x0476 is reached on every boot by definition
# — it's where the "default sound" originates.
#
# Main at 0x0476 starts with:  CLR A (E4); MOV P1, A (F5 90); LCALL 0x1513.
# Our three patch bytes `12 1A 08` (LCALL PlayJingle) replace the CLR A +
# MOV P1, A pair exactly, and the jingle restores both at its own start
# before running, then RETs back to 0x0479 (the next instruction, LCALL
# X1513, unchanged).


def _build_ljmp_patch(mem: dict[int, int]) -> dict[int, int]:
    """Verify main at STOCK_MAIN starts with the expected CLR A; MOV P1, A
    sequence, then emit a 3-byte overwrite turning it into LCALL JINGLE_HOOK."""
    expected = [(STOCK_MAIN, 0xE4), (STOCK_MAIN + 1, 0xF5), (STOCK_MAIN + 2, 0x90)]
    for a, b in expected:
        if mem.get(a) != b:
            sys.exit(
                f"FATAL: main at 0x{STOCK_MAIN:04X} doesn't start with the"
                f" expected `CLR A; MOV P1, A` sequence; got 0x{mem.get(a,0):02X}"
                f" at 0x{a:04X}, want 0x{b:02X}."
            )
    return {
        STOCK_MAIN:     0x12,                            # LCALL opcode
        STOCK_MAIN + 1: (JINGLE_HOOK >> 8) & 0xFF,       # target high byte
        STOCK_MAIN + 2:  JINGLE_HOOK       & 0xFF,       # target low byte
    }

# Memory layout of the jingle, packed into the 0x1A08..0x1A58 gap:
#   0x1A08..0x1A46   PlayJingle (63 bytes: 3-byte prefix + 60-byte body)
#   0x1A47..0x1A58   melody table (18 bytes)
#
# PlayJingle starts with `CLR A; MOV P1, A` — the two instructions we
# displaced from the top of main with the `LCALL 0x1A08` patch. So the
# subroutine restores main's intended entry state before running the
# melody, then RETs back to 0x0479 (the LCALL X1513 that's the next thing
# main does anyway).
PLAYER_ADDR = JINGLE_HOOK            # 0x1A08
MELODY_ADDR = PLAYER_ADDR + 3 + 60   # 0x1A47

# PlayJingle subroutine (63 bytes). Preamble preserves main's entry
# behaviour, then walks the melody table at MELODY_ADDR, drives PWM2 at 50%
# duty for each note, silences PWM2 and clears PWMRUN on terminator, then
# RETs (back to 0x0479 — stock main continues from there).
PLAYER_DATA = bytes([
    # Preamble: replicate the main entry bytes we overwrote with LCALL.
    0xE4,                                                 # CLR A
    0xF5, 0x90,                                           # MOV P1, A
    # Body (unchanged from earlier revisions):
    0x90, (MELODY_ADDR >> 8) & 0xFF, MELODY_ADDR & 0xFF,  # MOV DPTR, #MELODY_ADDR
    # NoteLoop:
    0xE4, 0x93, 0xF5, 0xF0, # CLR A; MOVC A,@A+DPTR; MOV B, A
    0xB4, 0xFF, 0x09,       # CJNE A, #0xFF, notend
    # End path:
    0xE4, 0xF5, 0xD4, 0xF5, 0xDC,  # CLR A; MOV PWM2H,A; MOV PWM2L,A
    0x53, 0xD8, 0x3F,              # ANL PWMCON0, #0x3F
    0x22,                          # RET
    # notend:
    0x74, 0x01, 0x93, 0xFF,        # MOV A,#1; MOVC A,@A+DPTR; MOV R7,A
    0x74, 0x02, 0x93, 0xFE,        # MOV A,#2; MOVC A,@A+DPTR; MOV R6,A
    0xA3, 0xA3, 0xA3,              # INC DPTR x3
    0x85, 0xF0, 0xD1,              # MOV PWMPH, B
    0x8F, 0xD9,                    # MOV PWMPL, R7
    0xE5, 0xF0, 0xC3, 0x13,        # MOV A,B; CLR C; RRC A
    0xF5, 0xD4,                    # MOV PWM2H, A
    0xEF, 0x13,                    # MOV A,R7; RRC A
    0xF5, 0xDC,                    # MOV PWM2L, A
    0x43, 0xD8, 0xC0,              # ORL PWMCON0, #0xC0  (LOAD + PWMRUN)
    # Delay R6 ticks:
    0x7D, 0xFF,                    # MOV R5, #0xFF
    0x7C, 0xFF,                    # MOV R4, #0xFF  (Delay1)
    0xDC, 0xFE,                    # DJNZ R4, Delay2 (self)
    0xDD, 0xFA,                    # DJNZ R5, Delay1
    0xDE, 0xF6,                    # DJNZ R6, (MOV R5)
    0x80, 0xC7,                    # SJMP NoteLoop
])

# 4) Melody table at MELODY_ADDR (18 bytes). Three bytes per note:
#    period_hi, period_lo, duration_ticks. period_hi == 0xFF ends the table.
#    Period = round(16_000_000 / frequency_Hz).
MELODY_DATA = bytes([
    0x4F, 0xB8, 0x0A,  # G5  784 Hz  10 ticks
    0x3B, 0xB2, 0x0A,  # C6 1047 Hz  10 ticks
    0x2F, 0x63, 0x0A,  # E6 1319 Hz  10 ticks
    0x27, 0xDC, 0x10,  # G6 1568 Hz  16 ticks
    0x1D, 0xD9, 0x18,  # C7 2093 Hz  24 ticks
    0xFF, 0xFF, 0x00,  # terminator
])


# ---------------------------------------------------------------------------
# Intel-HEX helpers
# ---------------------------------------------------------------------------

def _checksum(length: int, addr: int, rec_type: int, data: bytes) -> int:
    return (-(length + (addr >> 8) + (addr & 0xFF) + rec_type + sum(data))) & 0xFF


def encode_record(addr: int, data: bytes, rec_type: int = 0) -> str:
    chk = _checksum(len(data), addr, rec_type, data)
    return f":{len(data):02X}{addr:04X}{rec_type:02X}{data.hex().upper()}{chk:02X}"


def _decode_record(line: str):
    """Return (length, addr, rec_type, data) or None if not a data line."""
    if not line.startswith(":"):
        return None
    length = int(line[1:3], 16)
    addr = int(line[3:7], 16)
    rec_type = int(line[7:9], 16)
    data = bytes.fromhex(line[9:9 + 2 * length])
    return length, addr, rec_type, data


# ---------------------------------------------------------------------------
# Patch
# ---------------------------------------------------------------------------

def _overlay_byte_patches(line: str, patches: dict[int, int]) -> str:
    """If any byte in `patches` falls inside this record, return a new record
    with those bytes overwritten and the checksum recomputed. Otherwise
    return the line unchanged. Address and length are preserved."""
    decoded = _decode_record(line)
    if decoded is None:
        return line
    length, addr, rec_type, data = decoded
    if rec_type != 0:
        return line
    touched = False
    buf = bytearray(data)
    for target, byte in patches.items():
        if addr <= target < addr + length:
            buf[target - addr] = byte
            touched = True
    if not touched:
        return line
    return encode_record(addr, bytes(buf), rec_type)


def _chunk_record(addr: int, data: bytes, max_bytes: int = 16) -> list[str]:
    """Split a block of bytes into Intel-HEX data records of up to
    `max_bytes` each. Record start addresses are not re-aligned."""
    out = []
    off = 0
    while off < len(data):
        n = min(max_bytes, len(data) - off)
        out.append(encode_record(addr + off, data[off:off + n]))
        off += n
    return out


def apply_patch(src: pathlib.Path, dst: pathlib.Path) -> None:
    text = src.read_text(encoding="ascii", errors="strict")
    lines_raw = text.replace("\r\n", "\n").split("\n")

    # First pass: build a memory image so we can locate the LJMP to patch.
    mem: dict[int, int] = {}
    for line in lines_raw:
        decoded = _decode_record(line)
        if decoded is None:
            continue
        length, addr, rec_type, data = decoded
        if rec_type != 0:
            continue
        for i, b in enumerate(data):
            mem[addr + i] = b
    ljmp_patch = _build_ljmp_patch(mem)
    ljmp_addr = min(ljmp_patch)

    out_lines: list[str] = []
    eof_idx: int | None = None
    verify_patches = dict(ljmp_patch)
    for line in lines_raw:
        decoded = _decode_record(line)
        if decoded is None:
            # Preserve @, $, blank, and any other non-record line verbatim.
            out_lines.append(line)
            continue
        length, addr, rec_type, data = decoded
        if rec_type == 1:  # EOF
            eof_idx = len(out_lines)
            out_lines.append(line)
            continue
        if rec_type != 0:
            out_lines.append(line)
            continue
        patched = _overlay_byte_patches(line, ljmp_patch)
        if patched != line:
            for target in list(verify_patches):
                if addr <= target < addr + length:
                    del verify_patches[target]
        out_lines.append(patched)

    if verify_patches:
        sys.exit(
            "FATAL: these LJMP-patch bytes have no matching original record:\n  "
            + ", ".join(f"0x{a:04X}" for a in sorted(verify_patches))
        )
    print(f"  LJMP redirect: 0x{ljmp_addr:04X}..0x{ljmp_addr + 1:04X} → 0x{JINGLE_HOOK:04X}")
    if eof_idx is None:
        sys.exit("FATAL: input has no Intel-HEX EOF record.")

    # Emit new records for the three new regions, inserted just before EOF.
    new_records: list[str] = []
    new_records.extend(_chunk_record(PLAYER_ADDR, PLAYER_DATA))
    new_records.extend(_chunk_record(MELODY_ADDR, MELODY_DATA))

    out_lines = out_lines[:eof_idx] + new_records + out_lines[eof_idx:]

    # Preserve the original file's trailing bytes EXACTLY. The original
    # plaintext ends with its EOF record, a CRLF, and then raw NUL bytes
    # (AES padding from the outer decrypt), and never a trailing CRLF
    # after those NULs. If we add one, we shift the AES block alignment
    # of every ciphertext block after the EOF, and the stock flasher
    # rejects the resulting ciphertext mid-stream.
    #
    # `out_lines` here contains the result of `text.replace("\r\n","\n").split("\n")`
    # with modifications applied in order; the final element is the NUL
    # padding block from after the EOF record. Join with CRLF and emit
    # with NO trailing newline to match the original byte layout.
    while out_lines and out_lines[-1] == "":
        out_lines.pop()
    out_text = "\r\n".join(out_lines)
    dst.write_text(out_text, encoding="ascii")

    total_patch_bytes = (
        len(ljmp_patch) + len(PLAYER_DATA) + len(MELODY_DATA)
    )
    print(
        f"{src.name} → {dst.name}: "
        f"{total_patch_bytes} patched bytes, {len(new_records)} new records inserted; "
        f"original record layout preserved"
    )


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("input", type=pathlib.Path, help="input plaintext firmware (.hex)")
    ap.add_argument("output", type=pathlib.Path, help="output plaintext firmware (.hex)")
    args = ap.parse_args()
    apply_patch(args.input, args.output)


if __name__ == "__main__":
    main()
