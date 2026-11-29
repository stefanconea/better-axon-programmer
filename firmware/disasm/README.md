# Axon MK2 servo firmware — 8051 disassembly

Disassembled with a patched build of [d52](https://github.com/jblang/d52).
The patch swaps d52's generic 8052 SFR table for the **Nuvoton N76E003**
map (see `tools/sfr_n76e003_patch.txt`). Rebuild with
`tools/build_d52.sh`; regenerate the disassembly with
`tools/disasm.sh <input.sfm> <output_dir>`.

## Target chip: Nuvoton N76E003 (confirmed)

Three independent pieces of evidence pin it to N76E003:

1. **SFRS page selector at 0x91** — the init routine writes `0x04` to it,
   which only makes sense on the N76E003-family with a two-page SFR map.
2. **IAP registers at 0xA4..0xAF** — the firmware writes to `IAPTRG`
   (0xA4) and `IAPUEN` (0xA5), which is the N76E003's in-application
   self-programming interface. (How this firmware updates its own
   configuration page at runtime.)
3. **The SFR access pattern matches the N76E003 PWM/ADC/UART layout exactly**
   (`PWM0H..PWM3L` at 0xD2..0xDD, `PWMCON0` at 0xD8, `ADCCON*` at
   0xE1..0xE8, `SCON_1` at 0xF8).

Datasheet / SDK: <https://www.nuvoton.com/products/microcontrollers/8bit-8051-mcus/n76e003-series/>.

**Package pinout recap** (TSSOP-20 is the common servo footprint):

```
P0.7 ← RXD                  P2.0 ← reset (shared with ICP)
P0.6 ← TXD                  P3.0 → (output)
P0.5 ← STADC (ext trigger)
P0.4 ← capture in
P0.1 ← MISO / PWM0
P0.0 ← MOSI / PWM1
P1.4 ← SDA
P1.3 ← SCL
P1.6 ← TXD_1
P1.0..P1.7 ← PWM2..PWM5 outputs (motor drive)
```

## Flash layout as it ships

```
0x0000..0x03FF   bootloader (not in this image; vendor LDROM, on-chip)
0x0400..0x0405   application vector stubs:
                   0x400: LJMP 0x19F6   ← app reset (jumped into by boot)
                   0x403: LJMP 0x1977   ← Timer0 ISR
0x0406..0x0475   padding + a small table at 0x440 pointing to X171D
0x0476..0x1512   main code
0x1513..0x194F   hardware init block
0x195E..        delay/timing helpers (called with LCALL + r7 as count)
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
provisioning. **If you patch the firmware, preserve this device-info
block** at `0x1C21..0x1C3C` unless you intend to re-brand the device.

## How the init routine configures the chip

```asm
X1513:  CLR  A
        MOV  SADDR, A           ; clear UART slave address
        MOV  EIPH1, #0x80       ; high-prio for EIP1.7 (PWM?)
        MOV  R7, #0x02
        LCALL X195E             ; delay ~2 ticks
        MOV  EIP, #0x06         ; interrupt priority (PWM + ADC high-prio)
        CLR  EA
        MOV  CKEN, #0xDE        ;  ← CKEN double-write (not TA/2-step unlock
        MOV  CKEN, #0xAD        ;    — just two config writes; 0xAD leaves
                                ;    HIRC + USBCLK off, PWMCLK + ADCCLK on)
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

## Files

| file | what |
|------|------|
| `firmware.header.bin` | 16-byte .sfm header (for round-trip) |
| `firmware.plaintext.hex` | decrypted plaintext (`@` + `$` + `:` lines) |
| `firmware.hex` | just the Intel HEX `:` records (d52 input) |
| `firmware.d52` | d52 disassembly (the file you read) |
| `firmware.ctl` | d52 control-file: its code-vs-data decisions |

Legacy sample, regenerate with `tools/disasm.sh` to refresh:

- `axon_mk2_servo.{hex,d52,ctl}` — first disassembly run on the stock
  v1.1.2 Servo-Mode firmware.

## Patching workflow

1. `tools/disasm.sh …` — regenerate `.d52` (reads current `.sfm`).
2. Decide where to patch. Two common cases:
   - **Byte patch**: edit the right Intel HEX record in
     `firmware.plaintext.hex`, update its checksum, re-encrypt. Fine for
     flipping a constant or retargetting a short branch.
   - **Code patch**: splice new assembly. Write the fragment as a `.a51`
     file, `sdas8051 -o patch.rel patch.a51`, pull the raw bytes out
     and splice them into the plaintext at the address you want. Then
     fix up the surrounding records.
3. `tools/sfm_encrypt.py firmware.plaintext.hex new.sfm --header firmware.header.bin`.
4. Flash via stock `Axon Software MK2` (smoke test) or the new programmer.

## Known risky bits — read before patching

- **Don't touch `0x1C21..0x1C3C`** (serial / model string) unless
  intentionally re-branding. Stock software may refuse to connect to a
  servo whose model string doesn't match.
- **Don't touch `0x1AF0..0x1AFE`** (version string) unless you also want
  to invalidate the version check — the stock programmer reads this
  back after flashing and complains if it changes unexpectedly.
- **Timer0 ISR at `0x1977`** is tight. Changing its length changes
  interrupt latency and will throw the position-capture accuracy off —
  if you edit it, time your patch.
- **`IAPTRG` / `IAPUEN` writes in the init routine** are the firmware's
  own self-programming path. If you move that code, make sure the IAP
  address (`IAPAH/IAPAL`) is pointed at a safe page or you'll brick
  on first boot.
