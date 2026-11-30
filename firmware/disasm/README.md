# Axon MK2 firmware — disassembled

Per-firmware subdirectories, one for each `.sfm` processed through
`tools/process_sfm.sh`. Each subdir contains:

| file | what |
|------|------|
| `firmware.hex` | just the Intel-HEX `:` records (d52 input) |
| `firmware.d52` | d52 disassembly (the file you read) |
| `firmware.ctl` | d52 control-file: its code-vs-data decisions |
| `summary.txt`  | one-page cheat sheet: header, erase sectors, flash range, embedded strings |

The matching plaintext (`@` + `$` + `:` lines, ready to re-encrypt) is
one level up under `firmware/plaintext/<basename>.hex`, along with the
16-byte `.header.bin` captured for byte-exact round-trip.

To (re-)generate a firmware's disassembly from its `.sfm`:

```
tools/process_sfm.sh ~/Downloads/Axon_MAX_MK2_CR_Mode.sfm
```

The script copies the `.sfm` into `firmware/original/`, decrypts it,
runs d52, and writes the summary.

## Chip: not identified

An early note here called the chip a **Nuvoton N76E003** and said it was confirmed. It is not. The register names in
the `.d52` files come from that part's header (`tools/sfr_n76e003_patch.txt`), chosen because a few addresses looked
alike. Treat them as labels, not meaning.

What fits the N76E003: a page-select register at `0x91`, writes to `0xA4`/`0xA5` that look like its IAP registers, an
`0xDE`/`0xAD` write pair at `0x97`.

What does not fit, or is unexplained (found while reading the startup beep, `firmware/mods/startup_sound/`):

- `0xFB` / `0xFC` (named PMEN / PMD) are written as a pair holding the complement of a **16-bit counter**, bracketed by
  clearing and setting bit `0xDE`, and set to `0xFF` / `0xFF` right after. As an N76E003 PWM mask that makes no sense.
- `0xD4` / `0xD5` (named PWM2H / PWM3H) are given 8-bit-looking values (`0x7F`, `0xFB`, `0xFE`) and are used as one half
  of a motor-drive state together with `P1` values `0x10` / `0x20` / `0x40`.
- `docs/hid-protocol.md` already notes accesses (`IPH` written with `A5`/`F1`, `IAPTRG` with `02`/`12`) that do not look
  like a standard N76E003 sequence.

What the code does is still readable, and the startup-sound mod only reuses code and register writes the firmware already
performs, so it did not need the chip's name. **Confirm the part before writing any custom firmware that does something
the stock firmware does not already do** (anything that changes flash, clocks or new outputs).

Timing in this repository (`tools/emu8051.py`) counts classic 8051 machine cycles and assumes 16 MHz. The chip's real
clock and instruction timing are unknown, so absolute times and pitches are a model; counts and ratios are exact.

## Shared boilerplate (common to all four MK2 .sfm files)

- **`.sfm` wrapper**: 16-byte opaque header + AES-128-CBC NoPadding
  payload, key `77 0B AC D9 28 01 CE 8A 30 2D A2 10 CD 24 8D 1F`,
  IV 16× zero. See `firmware/spec/sfm_format.md`.
- **Bootloader (LDROM, `0x0000..0x03FF`)**: on-chip, not in any `.sfm`.
- **Application vector stubs at `0x0400..0x0405`**: `LJMP app_reset`
  then `LJMP timer0_isr` is the layout the Servo-Mode firmware uses;
  worth confirming per-variant (the CR-Mode firmware may lay out its
  interrupts differently).
- **Device-info block at the top of flash**: version string, serial slot
  (`0000********` placeholder), model slot (`<model>******#`
  placeholder). Programmer fills the `*` runs via IAP.

## Risky bits to warn modifiers about (per the Servo-Mode walk-through)

1. Don't touch the serial/model slot unless intentionally re-branding —
   stock software may refuse to connect if the model string changes.
2. Don't touch the version string unless you also want to invalidate
   the programmer's version check.
3. Timer0 ISR is tight — changing its length throws off position
   capture timing.
4. `IAPTRG` / `IAPUEN` writes in the init routine are the firmware's
   own self-programming path. Moving that code without redirecting
   `IAPAH/IAPAL` will brick on first boot.

## The four MK2 variants at a glance

| variant | version | flash range | code bytes used | d52 lines |
|---|---|---|---|---|
| MAX MK2 Servo Mode | ASSV32 07/07/25 | 0x0400..0x1C5F | 6007 | 3291 |
| MAX MK2 CR Mode    | ASSV34 08/06/25 | 0x0400..0x1C5F | 4526 | 2405 |
| MINI MK2 Servo Mode| ASSV32 07/07/25 | 0x0400..0x1C5F | 6007 | 3291 |
| MINI MK2 CR Mode   | ASSV34 08/06/25 | 0x0400..0x1C5F | 4526 | 2406 |

Two **distinct codebases**: Servo Mode (version `ASSV32`) and CR Mode
(version `ASSV34`, built one day earlier). Servo Mode is ~33% larger
than CR Mode and 85% different in the bytes they overlap — these are
not patches of each other, they are genuinely separate programs.

## Finding: MAX and MINI ship the SAME binary

The MAX and MINI variants of the same mode differ in only **9–10 bytes**
total — one configuration/calibration block at `0x1C00..0x1C20` and the
model-string slot at `0x1C30`. Everything else is byte-identical.

```
MAX vs MINI, same mode:
  0x1C02  MAX=0x78  MINI=0x82  config/calibration
  0x1C08  MAX=0x78  MINI=0x50  config/calibration
  0x1C15  MAX=0x22  MINI=0x20  config/calibration (CR mode: 0x21 → 0x20)
  0x1C2D  MAX=0x1A  MINI=0x14  config/calibration (CR only)
  0x1C31..1C36                 model string "MAX" vs "MIN"
```

So "MAX" and "MINI" aren't two different firmware families — they're
the same firmware with three or four calibration bytes patched before
flashing. That's valuable to us: anything we learn by reverse-engineering
one chassis applies verbatim to the other. The config bytes at
`0x1C02`, `0x1C08`, `0x1C15`, `0x1C2D` are almost certainly motor /
gearing / current-limit constants (TBD which is which; worth
tracking down in the decompile once we can run the firmware on a
scope).

**Practical consequence:** patch a Servo-Mode firmware once, re-apply
the MAX↔MINI config-byte diff, and you have both chassis variants.

## Per-firmware notes

Each subdir has:
- `firmware.d52` — the full disassembly
- `summary.txt` — at-a-glance header / erase map / embedded strings
- `walkthrough.md` — variant-specific notes

The deep walk-through of the init routine, Timer0 ISR, and interrupt
sequence lives in `Axon_MAX_MK2_Servo_Mode/walkthrough.md`; the other
three variants reference it rather than repeat it, and call out only
what's genuinely different.
