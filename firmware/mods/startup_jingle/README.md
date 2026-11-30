> **SUPERSEDED. Do not flash these files.** They drive `PWM2` with period/duty tricks that do not match how the
> firmware makes sound, and they never played anything audible. The working mod is `firmware/mods/startup_sound/`,
> which reuses the firmware's own beep routine and was confirmed on a real MAX MK2. This page is kept as history.

# Startup jingle mod

Plays a short original ~1-second ascending chime through the motor coil
at servo power-up, before the main control loop takes over. The jingle
is an original composition — a C-major arpeggio rising from G5 to C7.

## What it changes

Four regions, all inside the already-erased `0x1C00..0x1DFF` flash
sector (so no new erase-marker directives needed):

| address | size | purpose |
|---|---|---|
| `0x1A05` | 3 bytes | Redirect reset handler's final `LJMP 0x0476` to `LJMP 0x1C70` |
| `0x1C70` | 6 bytes | Trampoline: `LCALL PlayJingle; LJMP 0x0476` (original main) |
| `0x1C80` | 60 bytes | `PlayJingle` subroutine: walks melody table, drives PWM2 |
| `0x1D00` | 18 bytes | Melody table: 5 notes × 3 bytes + 3-byte terminator |

Total mod footprint: 87 bytes, all in one 512-byte sector. Everything
outside those four regions is byte-identical to the stock firmware.

## How it sounds

Rising arpeggio, ~1.0 s total:

```
G5  784 Hz  ~160 ms   ┐
C6 1047 Hz  ~160 ms   ├ ascending triad
E6 1319 Hz  ~160 ms   ┘
G6 1568 Hz  ~260 ms   dominant
C7 2093 Hz  ~380 ms   resolve, octave above start
```

PWM2 is driven with a 50% duty square wave at each note's frequency.
The motor coil + driver translate the PWM frequency into an audible
tone via magnetostriction (same mechanism that makes stepper motors
"sing").

## Files

```
jingle.a51                — human-readable 8051 assembly reference
plaintext/<name>.hex      — patched plaintext for all four MK2 variants
sfm/<name>.sfm            — encrypted, ready to flash with the stock programmer
```

The patcher itself lives in `tools/patch_startup_jingle.py` and the
byte array there is the source of truth; `jingle.a51` is the
documentation. Edit both when you change the mod.

## Known unknowns (read before you flash)

1. **PWM2 is assumed to drive the motor.** The stock init writes high
   duty to `PWM2H` which is the strongest hint, but we haven't
   confirmed on a scope. If PWM2 actually drives a status LED or an
   unused pin, you'll get a silent boot (no harm). If it drives the
   wrong motor-driver input, the servo may move unexpectedly during
   the jingle.
2. **The mod overrides `PWMPH:PWMPL`** (the common PWM period, shared
   by all 6 channels). If the stock main loop re-initializes those
   before running its servo-control PWM, no lasting effect. If it
   relies on them being at init-time values, the post-jingle PWM
   chopper runs at ~2 kHz instead of the original frequency. Not
   damaging at normal supply voltage, but could change motor behavior.
3. **The jingle enables `PWMRUN`.** If the stock firmware expects PWM
   to be off until it explicitly starts it, there's a 1-second window
   where PWM is active and pushing energy through whichever channel
   wiring reaches the motor driver. On the production servo this is
   safe (the driver's handling PWM2 + PWM3 continuously anyway); on a
   bench prototype with bare MOSFETs and no dead-time it could be a
   problem.

## Recommended flash procedure

1. First flash with the motor **not mechanically loaded** (horn off, or
   disconnected from any linkage). If something unexpected happens,
   nothing bends.
2. Use a current-limited bench supply if available — set ~1.5× idle
   draw as the cutoff.
3. Keep the matching stock `.sfm` ready (one directory up, under
   `firmware/original/`); re-flash it to revert at any time.
4. Flash on the bench, not in-situ.

## What can and can't go wrong

- **Chip brick:** no. Our code is in APROM (reflashable), the Nuvoton
  LDROM bootloader is untouched, the CONFIG0..CONFIG4 lock/boot-source
  bits are untouched. The stock Axon programmer can always re-flash
  the stock `.sfm` over our mod.
- **Motor damage:** very unlikely at 1 second of audio-band PWM on a
  normal-voltage supply. Servos tolerate much worse.
- **Weird boot behavior:** possible. See the three unknowns above.
- **No sound at all:** possible if PWM2 doesn't actually reach the
  motor coil on this product. Safe failure mode.

## Reverting

Re-flash the matching stock `.sfm` from `firmware/original/`.
