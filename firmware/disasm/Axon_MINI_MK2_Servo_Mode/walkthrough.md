# Axon MINI MK2 Servo Mode — walk-through

**Same binary as `Axon_MAX_MK2_Servo_Mode`**, with three config bytes
and the model string overlaid. See
`firmware/disasm/README.md` for the MAX↔MINI diff table and
`Axon_MAX_MK2_Servo_Mode/walkthrough.md` for the full code
walk-through of this codebase.

Overlay relative to the MAX Servo image:

```
0x1C02:  0x78 → 0x82   config/calibration byte 0
0x1C08:  0x78 → 0x50   config/calibration byte 1
0x1C15:  0x22 → 0x20   config/calibration byte 2
0x1C31..1C36:  "MAX" → "MIN"  (model string prefix; overall slot width unchanged)
```

Everything else — init routine, Timer0 ISR, PWM setup, IAP machinery,
version string `ASSV32 07/07/25` — is byte-identical to the MAX
Servo Mode build.
