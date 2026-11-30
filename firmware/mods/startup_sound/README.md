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

## Why it should be safe (and the checks that say so)

No hardware can tell us it is safe, so `tools/verify_startup_sound.py` runs the stock beep and the patched one through
an 8051 emulator (`tools/emu8051.py`) running the real firmware bytes, and fails unless the patched one stays inside what
the stock beep already does:

- it touches only the registers the stock beep touches (`P1`, `PWM3H`, `0xFB`, `0xFC`, the strobe);
- `P1` and `PWM3H` only take values the stock beep gives them, and every `0xFB`/`0xFC` pattern is one the stock beep
  writes (300 of 300);
- no state is held more than 1.3x as long as in the stock beep (it is 1.22x: 158 us against 129 us in the model);
- the motor is driven at most 3x as long in total (it is 1.31x: 203 ms against 155 ms);
- it leaves the stack and the two counters exactly as the stock beep leaves them;
- each note's pitch matches what was asked, within 2%.

```
python3 tools/emu8051.py --selftest
python3 tools/startup_sound.py firmware/plaintext/Axon_MAX_MK2_Servo_Mode.hex out.hex
python3 tools/verify_startup_sound.py firmware/plaintext/Axon_MAX_MK2_Servo_Mode.hex out.hex
python3 tools/sfm_encrypt.py out.hex out.sfm --header firmware/plaintext/Axon_MAX_MK2_Servo_Mode.header.bin
axon-cli flash --sim --yes out.sfm        # flash to the simulated servo first
```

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
axon-cli jingle firmware/original/Axon_MAX_MK2_Servo_Mode.sfm out.sfm --notes "G6:70 C7:70 r:40 E7:200" [--scale 95]
```

Notes are `C`..`B` with `#` or `b` and an octave, `:` and milliseconds; `r` is a rest. `--notes` and the editor's
*Import a ringtone* box also take an RTTTL ringtone (`Name:b=95,o=5,d=4:c4,8c6,...`).

Limits: the pitch must be about 1.5 to 8 kHz (a motor state may not be held longer than 1.3x the stock beep does), so an
imported ringtone is moved up by whole octaves to fit, and a note still outside is moved by octaves on its own. There is
**no limit on length** (the player table holds about 27 notes/rests). The emulator checks covered motor drive up to 3x the
stock beep (about 460 ms); past that the app and CLI say so, and the motor and its driver may warm up. Set
`ALLOW_LONG=1` for the verifier to accept a longer jingle.
To check a result against the stock beep in the emulator:

```
python3 tools/sfm_decrypt.py out.sfm out.hex
python3 tools/verify_startup_sound.py firmware/plaintext/Axon_MAX_MK2_Servo_Mode.hex out.hex "G6:70 C7:70 r:40 E7:200"
```

`tools/startup_sound.py` is the older Python builder (fixed melody); the Rust code in
`crates/axon-core/src/update/jingle.rs` is what the app uses.

## What is not known

- **Absolute pitch.** The model assumes one machine cycle per 1/16 MHz. The chip's real clock and instruction timing are
  not known (the chip is not identified, see `firmware/disasm/README.md`), so the notes may sound higher or lower than
  their names. The *intervals* between the notes are exact; to move the whole tune, scale all frequencies (or change
  `FSYS_HZ`). Tell us what the stock beep and this melody sound like next to each other and we can calibrate it.
- The CR Mode images and the MINI image have not been patched/tried on hardware.
- It plays only on a real power-on reset (the stock beep's own condition): after a flash the servo may need a power cycle.
