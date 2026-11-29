# Axon MINI MK2 CR Mode — walk-through

**Same binary as `Axon_MAX_MK2_CR_Mode`**, with four config bytes and
the model string overlaid. See `firmware/disasm/README.md` for the
MAX↔MINI diff table and `Axon_MAX_MK2_CR_Mode/walkthrough.md` for
the full CR-Mode notes (log table at `0x1B04`, differences from the
Servo-Mode codebase, etc).

Overlay relative to the MAX CR image:

```
0x1C02:  0x78 → 0x82   config/calibration byte 0
0x1C08:  0x78 → 0x50   config/calibration byte 1
0x1C15:  0x21 → 0x20   config/calibration byte 2
0x1C2D:  0x1A → 0x14   config/calibration byte 3 (CR-only)
0x1C31..1C36:  "MAX" → "MIN"  (model string prefix; overall slot width unchanged)
```

Everything else — code, log table at `0x1B04`, version string
`ASSV34 08/06/25` — is byte-identical to the MAX CR Mode build.
