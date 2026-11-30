# Startup sound mod (Servo Mode)

Replaces the servo's startup beep with a short rising melody: **G6, C7, E7, then a held G7** (about 0.4 seconds).
**Confirmed on a real MAX MK2: it plays.**

| file | what |
|---|---|
| `sfm/Axon_MAX_MK2_Servo_Mode.sfm` | ready to flash (MAX MK2, Servo Mode). Flashed to a real MAX MK2: boots, answers, plays the melody. |
| `sfm/Axon_MINI_MK2_Servo_Mode.sfm` | the same patch for the MINI (identical code). **Not tried on a servo yet.** |
| `plaintext/*.hex` | the patched plaintext the `.sfm` files are made from |

The CR Mode images are not done yet: they use the same mechanism at different addresses.

## How the stock beep works (read from `firmware/disasm/Axon_MAX_MK2_Servo_Mode/firmware.d52`)

- At `0x0876` the firmware tests the **Startup beep** setting (config byte `0x1B`, bit 0, kept in RAM `0x3C`) and a
  power-on-reset flag. Only if both are set does it run the beep at `0x087E..0x08E4`: two groups of 300 calls of the
  tone routine, a pause between them, then it jumps to `0x0BB2`, which resets the two registers it used.
- **The tone routine at `0x1829` is a four-phase burst**, not a plain delay. State A (`PWM3H = 0xFB`, `P1 = 0x10`) for
  N counts, rest (`PWM3H = 0x7F`, `P1 = 0`), state B (`PWM3H = 0xFE`, `P1 = 0x20`) for N counts, rest. N is the 16-bit
  value in R6:R7. The pitch is set by N alone. The tables at `0x199A` / `0x19A2` hold `FB FE FD` against `10 20 40`,
  which looks like stepping a three-phase motor; the beep is the motor humming as it is stepped quickly.
- Around every call the stock loop writes a pattern into registers `0xFB` / `0xFC`, bracketed by clearing and setting
  bit `0xDE`.

## What the patch does

It changes **how long and at which N**, never **how the motor is driven**. It keeps the tone routine, the register
writes and the patterns, and changes only the values the stock code passes in (N for the pitch, the number of bursts
for the length).

- The first six bytes of the beep routine (`0x087E`) become `lcall 0x1A08` / `ljmp 0x0BB2`. Nothing else that exists is
  changed (the old beep code is left in place, now unreachable).
- A small player and its note table are added in the empty gap `0x1A08..0x1A83` (the gap runs to `0x1AEF`).
- The setting still controls it: with **Startup beep** off in the settings, nothing plays, as before.
- The image still ends at `0x1C5F`, like every vendor image.

## Limits

The patch keeps the stock tone routine, the stock register writes and the stock patterns, and changes only the pitch value
and the number of bursts. The app and `axon-cli jingle` refuse a pitch outside about 1.5 to 8 kHz (a motor state may not be
held longer than 1.3x the stock beep does). Motor drive time is not capped, but past 3x the stock beep (about 460 ms) the app
warns that the motor and its driver can warm up.

## Flashing and undoing it

Flash with the app (Flash firmware... > Choose a file...) or `axon-cli flash --yes <file>`. A flash rewrites the settings
page from the file, so the servo gets the file's default settings (Startup beep is on in these images). To undo it, flash
the stock image: the app's Flash firmware... window lists the built-in stock firmware for the connected servo, and
Recover servo... lists all four if the servo stops answering.

## Changing the melody

**In the app:** the **Jingle** menu. *Edit jingle...* opens the editor (notes, rests, lengths, pitch correction). Tick
*Patch my jingle into every flash* and every Servo Mode image you flash (built-in or a file) gets your jingle. It is off
by default, CR Mode images and Recover are never changed, and the confirmation window says what was patched. The choice
is kept in `jingle.txt` next to the settings library.

**On the command line** (no servo needed):

```
axon-cli jingle firmware/original/Axon_MAX_MK2_Servo_Mode.sfm out.sfm --rtttl "Name:b=95,o=5,d=4:c4,8c6,8d#6" [--scale 95]
```

The jingle is written as an RTTTL ringtone (`Name:b=95,o=5,d=4:c4,8c6,...`), in the editor's one text box or with
`--rtttl`. With no `--rtttl` the built-in jingle is used.

Limits: the pitch must be about 1.5 to 8 kHz (a motor state may not be held longer than 1.3x the stock beep does), so an
imported ringtone is moved up by whole octaves to fit, and a note still outside is moved by octaves on its own. There is
**no limit on length** (the player table holds about 27 notes/rests); past 3x the stock beep (about 460 ms of motor drive)
the app and CLI say so, and the motor and its driver may warm up.

## What is not known

- **Absolute pitch.** The model assumes one machine cycle per 1/16 MHz. The chip's real clock and instruction timing are
  not known (the chip is not identified, see `firmware/disasm/README.md`), so the notes may sound higher or lower than
  their names. The *intervals* between the notes are exact; to move the whole tune, scale all frequencies (or change
  `FSYS_HZ`). Tell us what the stock beep and this melody sound like next to each other and we can calibrate it.
- The CR Mode images and the MINI image have not been patched/tried on hardware.
- It plays only on a real power-on reset (the stock beep's own condition): after a flash the servo may need a power cycle.
