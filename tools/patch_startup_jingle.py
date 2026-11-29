#!/usr/bin/env python3
"""Add a startup jingle to an Axon MK2 firmware plaintext image.

Inserts a short original 5-note triumph chime (~1.0 s) that plays through
the motor coil before the main control loop starts. See
firmware/mods/startup_jingle/README.md for the walk-through and
firmware/mods/startup_jingle/jingle.a51 for the readable assembly source.

Input and output are *plaintext* Intel-HEX-with-@/$-extensions files
(as produced by `tools/sfm_decrypt.py`). Re-encrypt the output with
`tools/sfm_encrypt.py` to get a .sfm ready for the stock flasher.

Target chip: Nuvoton N76E003. All patched bytes live inside the
`0x1C00..0x1DFF` flash sector, which the stock programmer already
erases ($1C00 directive), so no new erase markers are needed.
"""
from __future__ import annotations

import argparse
import pathlib
import sys

# ---------------------------------------------------------------------------
# Patch bytes — hand-assembled 8051 (all addresses in APROM code space)
# ---------------------------------------------------------------------------

# 1) Redirect the reset handler's final LJMP from 0x0476 (original main) to
#    0x1C70 (our trampoline). The reset handler is at 0x19F6..0x1A07 and
#    ends with `02 04 76` (LJMP 0x0476) at 0x1A05.
PATCH_LJMP_REDIRECT = (0x1A05, bytes([0x02, 0x1C, 0x70]))

# 2) Trampoline at 0x1C70. After the jingle returns we jump to the original
#    main entry (0x0476), so we don't change its code.
PATCH_TRAMPOLINE = (0x1C70, bytes([
    0x12, 0x1C, 0x80,  # LCALL PlayJingle (at 0x1C80)
    0x02, 0x04, 0x76,  # LJMP 0x0476     (continue to stock main)
]))

# 3) PlayJingle subroutine at 0x1C80. Walks the melody table at 0x1D00,
#    playing each (period_hi, period_lo, duration) triple until it hits the
#    0xFFFF-period terminator. 50% duty square wave on PWM2.
PATCH_PLAYER = (0x1C80, bytes([
    # ------------------------------------------------------------------ 0x1C80
    0x90, 0x1D, 0x00,       # MOV DPTR, #0x1D00         ; melody table base
    # NoteLoop:                                            0x1C83
    0xE4,                   # CLR A
    0x93,                   # MOVC A, @A+DPTR           ; load period hi
    0xF5, 0xF0,             # MOV B, A                  ; B = period hi
    0xB4, 0xFF, 0x09,       # CJNE A, #0xFF, notend     ; terminator?
    # End path (reached terminator — silence PWM, clear RUN, return):
    0xE4,                   # CLR A
    0xF5, 0xD4,             # MOV PWM2H, A              ; duty hi = 0
    0xF5, 0xDC,             # MOV PWM2L, A              ; duty lo = 0
    0x53, 0xD8, 0x3F,       # ANL PWMCON0, #0x3F        ; clear PWMRUN + LOAD
    0x22,                   # RET
    # notend:                                              0x1C93
    0x74, 0x01,             # MOV A, #1
    0x93,                   # MOVC A, @A+DPTR           ; load period lo
    0xFF,                   # MOV R7, A                 ; R7 = period lo
    0x74, 0x02,             # MOV A, #2
    0x93,                   # MOVC A, @A+DPTR           ; load duration
    0xFE,                   # MOV R6, A                 ; R6 = duration ticks
    0xA3, 0xA3, 0xA3,       # INC DPTR x3               ; advance table ptr
    0x85, 0xF0, 0xD1,       # MOV PWMPH, B              ; set period hi
    0x8F, 0xD9,             # MOV PWMPL, R7             ; set period lo
    0xE5, 0xF0,             # MOV A, B
    0xC3,                   # CLR C
    0x13,                   # RRC A                     ; A = period_hi >> 1
    0xF5, 0xD4,             # MOV PWM2H, A              ; duty hi = period/2 hi
    0xEF,                   # MOV A, R7
    0x13,                   # RRC A                     ; A = period_lo >> 1
                            #                           ;     with bit from hi
    0xF5, 0xDC,             # MOV PWM2L, A              ; duty lo = period/2 lo
    0x43, 0xD8, 0xC0,       # ORL PWMCON0, #0xC0        ; LOAD + PWMRUN
    # Delay R6 ticks (triple-nested DJNZ, roughly 10-16 ms per tick at 16 MHz)
    0x7D, 0xFF,             # MOV R5, #0xFF
    # Delay1:                                              0x1CB2
    0x7C, 0xFF,             # MOV R4, #0xFF
    # Delay2:                                              0x1CB4
    0xDC, 0xFE,             # DJNZ R4, Delay2 (self)
    0xDD, 0xFA,             # DJNZ R5, Delay1
    0xDE, 0xF6,             # DJNZ R6, (MOV R5 above)
    0x80, 0xC7,             # SJMP NoteLoop             ; rel = -0x39
]))

# 4) Melody table at 0x1D00. Format: 3 bytes per note:
#        period_hi, period_lo, duration_ticks
#    Period = round(16_000_000 / frequency_Hz). A period_hi of 0xFF marks the
#    end of the table (no sentinel on duration). Duration tick is roughly
#    10-16 ms at 16 MHz with the triple-nested DJNZ above.
#
# Original 5-note jingle: G5 → C6 → E6 → G6 → C7 (ascending triad
# resolving up an octave from G5 to C7). Public-domain original.
JINGLE_NOTES = [
    (0x4F, 0xB8, 0x0A),  # G5  784 Hz   ~160 ms  (10 ticks)
    (0x3B, 0xB2, 0x0A),  # C6 1047 Hz   ~160 ms
    (0x2F, 0x63, 0x0A),  # E6 1319 Hz   ~160 ms
    (0x27, 0xDC, 0x10),  # G6 1568 Hz   ~260 ms  (16 ticks)
    (0x1D, 0xD9, 0x18),  # C7 2093 Hz   ~380 ms  (24 ticks)
    (0xFF, 0xFF, 0x00),  # terminator
]
PATCH_MELODY = (0x1D00, bytes(b for note in JINGLE_NOTES for b in note))

PATCHES = [
    PATCH_LJMP_REDIRECT,
    PATCH_TRAMPOLINE,
    PATCH_PLAYER,
    PATCH_MELODY,
]


# ---------------------------------------------------------------------------
# Intel-HEX helpers
# ---------------------------------------------------------------------------

def _checksum(length: int, addr: int, rec_type: int, data: bytes) -> int:
    return (-(length + (addr >> 8) + (addr & 0xFF) + rec_type + sum(data))) & 0xFF


def encode_record(addr: int, data: bytes, rec_type: int = 0) -> str:
    chk = _checksum(len(data), addr, rec_type, data)
    return f":{len(data):02X}{addr:04X}{rec_type:02X}{data.hex().upper()}{chk:02X}"


def apply_patch(src_path: pathlib.Path, dst_path: pathlib.Path) -> None:
    text = src_path.read_text(encoding="ascii", errors="strict")
    # Keep lines split on CRLF or LF; trailing NULs (from encrypt padding)
    # may appear after the EOF record — strip them when parsing.
    lines = [L for L in text.replace("\r\n", "\n").split("\n") if L and L != "\x00" * len(L)]
    lines = [L.rstrip("\x00") for L in lines]
    # Preserve @ header and $ erase-sector directives verbatim.
    header_lines = [L for L in lines if L.startswith("@") or L.startswith("$")]
    hex_lines = [L for L in lines if L.startswith(":")]

    # Build a dict of addr -> byte from all data records.
    mem: dict[int, int] = {}
    for rec in hex_lines:
        rec_type = int(rec[7:9], 16)
        if rec_type != 0:
            continue
        length = int(rec[1:3], 16)
        addr = int(rec[3:7], 16)
        for i in range(length):
            mem[addr + i] = int(rec[9 + 2 * i : 11 + 2 * i], 16)

    # Apply patches.
    for base, payload in PATCHES:
        for i, b in enumerate(payload):
            mem[base + i] = b

    # Emit records: walk contiguous runs, chunk into 16-byte lines.
    out_records: list[str] = []
    sorted_addrs = sorted(mem.keys())
    i = 0
    while i < len(sorted_addrs):
        run_start = sorted_addrs[i]
        j = i
        while j + 1 < len(sorted_addrs) and sorted_addrs[j + 1] == sorted_addrs[j] + 1:
            j += 1
        run_end = sorted_addrs[j]
        k = run_start
        while k <= run_end:
            # Keep records aligned to 16-byte lines when possible.
            next_boundary = (k // 16 + 1) * 16
            chunk_end = min(next_boundary, run_end + 1, k + 16)
            chunk = bytes(mem[a] for a in range(k, chunk_end))
            out_records.append(encode_record(k, chunk))
            k = chunk_end
        i = j + 1
    out_records.append(":00000001FF")

    out_text = "\r\n".join(header_lines + out_records) + "\r\n"
    dst_path.write_text(out_text, encoding="ascii")
    delta = sum(len(p) for _, p in PATCHES)
    print(
        f"{src_path.name} → {dst_path.name}: patched {delta} bytes across "
        f"{len(PATCHES)} regions; {len(hex_lines)} → {len(out_records) - 1} hex records"
    )


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("input", type=pathlib.Path, help="input plaintext firmware (.hex)")
    ap.add_argument("output", type=pathlib.Path, help="output plaintext firmware (.hex)")
    args = ap.parse_args()
    apply_patch(args.input, args.output)


if __name__ == "__main__":
    main()
