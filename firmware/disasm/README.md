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

## Target chip: Nuvoton N76E003 (shared across all MK2 variants)

Confirmed on the MAX MK2 Servo Mode build; identical SFR access pattern
is expected on the other three. Three independent pieces of evidence
pin it to N76E003:

1. **SFRS page selector at 0x91** — init writes `0x04`; only the
   N76E003-family has a two-page SFR map addressed this way.
2. **IAP registers at 0xA4..0xAF** — writes to `IAPTRG` (0xA4) and
   `IAPUEN` (0xA5), the N76E003's in-application self-programming.
3. **PWM/ADC/UART SFR layout matches the N76E003 datasheet exactly**
   (`PWM0H..PWM3L` at 0xD2..0xDD, `PWMCON0` at 0xD8, `ADCCON*` at
   0xE1..0xE8, `SCON_1` at 0xF8).

Datasheet / SDK: <https://www.nuvoton.com/products/microcontrollers/8bit-8051-mcus/n76e003-series/>.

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

## Per-firmware notes

See each subdir's `summary.txt` and the top of its `firmware.d52` for
variant-specific details. The deep walk-through (init routine,
embedded strings, interrupt sequence) is written up for the MAX MK2
Servo Mode build; the other three variants should repeat most of it
and we'll call out any divergence inline.
