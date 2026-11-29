# Axon MAX MK2 CR Mode — walk-through

Continuous-Rotation mode. Separate codebase from Servo Mode (version
`ASSV34 08/06/25` vs Servo's `ASSV32 07/07/25`), smaller footprint
(4526 code bytes vs 6007), and at 85% bytes-differ it is a wholly
different program — not a patch of the Servo-Mode firmware.

- Same chip (Nuvoton N76E003) — the shared chip-ID evidence in
  `firmware/disasm/README.md` was gathered from the Servo-Mode build
  and the same SFR pattern holds here (SFRS at 0x91, IAP at 0xA4..0xAF,
  identical PWM/ADC map).
- Same `.sfm` wrapper, same AES key/IV.
- Same flash layout bounds (`0x0400..0x1C5F`) and same erase-sector
  map (`$0400`..`$1C00` every `0x200`).

## Embedded strings

| offset | bytes | meaning |
|--------|-------|---------|
| `0x1AF0` | `ASSV34 08/06/25` | CR Mode firmware, built 2025-06-08 |
| `0x1B04` | ascending-density log table (`" $'*-0357:<>...~"`) | lookup table (probably a dead-band or PWM response curve — the gaps compress near zero and expand toward the ends) |
| `0x1C21` | `0000********` | 8-char serial placeholder |
| `0x1C30` | `MAXMK2******#` | model string + variant slot |

The log table at `0x1B04` is the distinctive CR-mode feature — Servo
Mode doesn't have it. Looks like a precomputed response curve mapping
an 8-bit input to a monotonically-spaced output, which is what you'd
want to smooth stall-response or make low-speed rotation controllable.
Exact math still TBD; worth probing once we can scope the PWM output.

## MAX vs MINI (CR Mode)

Four config bytes + model string differ. See the cross-variant table in
`firmware/disasm/README.md`. The MINI build simply overlays:

```
0x1C02:  0x78 → 0x82
0x1C08:  0x78 → 0x50
0x1C15:  0x21 → 0x20
0x1C2D:  0x1A → 0x14
```

on the MAX image, plus the model-string rename.
