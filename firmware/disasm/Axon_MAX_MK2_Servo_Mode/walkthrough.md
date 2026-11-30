# Axon MAX MK2 Servo Mode — walk-through

The first firmware we annotated end-to-end. Most of what's here applies
to the other MK2 variants with small per-variant tweaks; the deep
read-through lives here rather than being repeated in every subdir.

## Flash layout as it ships

```
0x0000..0x03FF   bootloader (not in this image; vendor LDROM, on-chip)
0x0400..0x0405   application vector stubs:
                   0x400: LJMP 0x19F6   ← app reset (jumped into by boot)
                   0x403: LJMP 0x1977   ← Timer0 ISR
0x0406..0x0475   padding + a small table at 0x440 pointing to X171D
0x0476..0x1512   main code
0x1513..0x194F   hardware init block
0x195E..        delay/timing helpers (LCALL + r7 as count)
0x1977..0x1991   Timer0 ISR — captures TH0/TL0 on P0.5 edge
0x19F6..0x1A07   application reset handler:
                   MOV  P1, #0x00
                   ANL  PWMPL, #0xBF   ; clear bit 6
                   ORL  EIPH1, #0x80   ; set EIPH1.7
                   ORL  PWMPL, #0x02   ; set bit 1
                   MOV  SP, #0x7B
                   LJMP 0x0476         ; → main
0x1AF0..0x1AFE   version string: "ASSV32 07/07/25"
0x1C21..0x1C2C   serial-number slot: "0000********"
0x1C30..0x1C3C   model slot:         "MAXMK2******#"
```

Entry sequence on power-up:

```
boot → LJMP 0x0400 → LJMP 0x19F6  (app reset)
                   → init SP, SFRs
                   → LJMP 0x0476   (main)
                   → LCALL 0x1513  (hardware init — PWM, UART, ADC, GPIO)
                   → main control loop
```

## Embedded strings

| offset | bytes | meaning |
|--------|-------|---------|
| `0x1AF0` | `ASSV32 07/07/25` | version "AxonServoSoftware V3.2" + build date 2025-07-07 |
| `0x1C21` | `0000********` | 8-char serial placeholder (filled by factory / programmer) |
| `0x1C30` | `MAXMK2******#` | model string + 6-char variant/revision slot |

The `*` runs are **unprogrammed** (literal `0x2A` bytes in flash). Stock
programmer fills them in via IAP on first boot or during factory
provisioning.

## Init-routine walk-through (`X1513`)

```asm
X1513:  CLR  A
        MOV  SADDR, A           ; clear UART slave address
        MOV  EIPH1, #0x80       ; high-prio for EIP1.7 (PWM?)
        MOV  R7, #0x02
        LCALL X195E             ; delay ~2 ticks
        MOV  EIP, #0x06         ; interrupt priority (PWM + ADC high-prio)
        CLR  EA
        MOV  CKEN, #0xDE        ;  ← CKEN double-write (two config writes;
        MOV  CKEN, #0xAD        ;    0xAD leaves HIRC + USBCLK off,
                                ;    PWMCLK + ADCCLK on)
        MOV  CAPCON3, #0xFB     ; capture pin assignment
        MOV  IAPTRG, #0x02      ; ← IAP: page-erase prep
        MOV  PWM2H, #0xFF       ; PWM ch2 duty high
        MOV  P0, #0xFF          ; drive P0 high (pull-ups on)
        MOV  EIP1, #0xC8        ; more interrupt priorities
        CLR  A
        MOV  0FDh, A            ; (0xFD — page-1 PWMnL mirror)
        MOV  P1, A              ; clear P1
        MOV  CAPCON4, #0x77
        MOV  IAPUEN, #0x77      ; ← IAP: unlock APROM update
        MOV  PWM3H, #0x7F       ; PWM ch3 duty high
        MOV  P2, #0x01
        MOV  IAPAL, #0x01       ; IAP address low
        MOV  ADCCON1, A
X154E:  MOV  ADCCON2, #0x01
        MOV  ADCDLY, #0x40
        MOV  AINDIDS, #0x05     ; disable analog on P0.0 and P0.2
        MOV  CKCON, #0x01
        CLR  TF0 / TF1 / TR0 / TR1
        MOV  TMOD, #0x99        ; T0+T1 both mode 1 (16-bit), both gate off
        ...                     ; clear TL0/TH0/TL1/TH1 and SCON setup
```

So on power-up the firmware:

1. Primes the interrupt priority registers (EIP, EIP1, EIPH1).
2. Configures clocks: `CKEN = 0xAD` keeps PWMCLK + ADCCLK running,
   HIRC trimmed at 16 MHz.
3. Arms the IAP machinery (writes to `IAPTRG` and `IAPUEN`) — this is
   how the firmware writes back its own serial/model slot later.
4. Sets up PWM channels 2 and 3 (motor-drive outputs) with initial
   duty cycles.
5. Configures Timer0 for 16-bit mode (used by the capture ISR at 0x1977).
6. Initializes the ADC (channels filtered by `AINDIDS`).

## Pins and registers: what the code shows (chip not identified)

The register names in `firmware.d52` come from a Nuvoton N76E003 header and are only labels (see `firmware/disasm/README.md`).
An earlier version of this file listed an N76E003 pinout here; it was a guess and is removed. What the code itself shows:

- Port 1 pins P1.4 / P1.5 / P1.6 are driven with `0x10` / `0x20` / `0x40` one at a time, together with a value in `0xD5`:
  the tables at `0x199A` and `0x19A2` hold `FB FE FD` against `10 20 40`. That looks like stepping a three-phase motor.
  The startup beep plays two of those states (`firmware/mods/startup_sound/README.md`).
- `0xFB` / `0xFC` are written as a pair, bracketed by clearing and setting bit `0xDE`.
- The timing loops (`0x195E`, the tone routine at `0x1829`) are plain counting loops on R4:R5 against R6:R7.
