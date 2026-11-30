# better axon programmer

Open replacement for the stock "Axon Software MK2" servo flasher, so we
can run our own custom firmware on servos we own.

## Status

- **Stock programmer reverse-engineered** from `Axon_Software_MK2_v1.1.2.exe`
  (.NET Framework 4.5.2, Dotfuscator-obfuscated).
- **`.sfm` container format understood**, byte-for-byte round-trippable
  through our own tools. See `firmware/spec/sfm_format.md`.
- **Firmware decrypted** and the plaintext Intel HEX is checked into the
  repo under `firmware/plaintext/`.
- **Target chip: not identified.** Early notes called it a Nuvoton N76E003,
  but later reading of the code does not fit that part cleanly (see
  `firmware/disasm/README.md`). The register names in the disassembly are
  labels borrowed from that part's header, not facts.
- **Firmware disassembled** with a patched `d52` (register names borrowed
  from the N76E003 header, see above). Output is in `firmware/disasm/`.
- **Custom startup sound works** (confirmed on a real MAX MK2): a rising
  four-note melody replaces the beep, built only from code and register
  writes the stock beep already uses. See `firmware/mods/startup_sound/`.
- **Embedded metadata recovered**: version `ASSV32 07/07/25` at
  `0x1AF0`, serial-number slot at `0x1C21`, model `MAXMK2` at `0x1C30`.
- **v1 servos supported too**: the older Axon v1 servos use `.sfw` files (AES key `T` x16), read and flashed by the app
  through the v1 programmer. See "Firmware file keys" below.
- **No additional firmware blobs in the stock exe** — the `.sfm` key is
  built at runtime from scattered `stfld` writes (why we had to
  decompile), the `.pcf` key is a literal in a resource.

## Firmware file keys

| Servo generation | File | Cipher | Key | Notes |
|---|---|---|---|---|
| v2 (MK2, programmer VID 0x0473) | `.sfm` | AES-128-CBC, zero IV, no padding | `77 0B AC D9 28 01 CE 8A 30 2D A2 10 CD 24 8D 1F` | 16-byte opaque header, then the encrypted text. Bootloader id `0822`. |
| v1 (Axon v1, programmer VID 0x0471) | `.sfw` | AES-128, header block in ECB, body in CBC with a zero IV, no padding | `54 54 54 54 54 54 54 54 54 54 54 54 54 54 54 54` (sixteen times ASCII `T`) | Header block = `<u32 LE text length> + 12 x 'x'`, encrypted on its own, then the encrypted text padded to 16 bytes. Bootloader id `0801`. |
| v2 program cards | `.pcf` | other key and IV | not recorded here | |

Both file types decrypt to the same text layout (`@<id><model>`, `$<page>` erase lines, `:<record>` Intel HEX
records, `:00000001FF`). The v1 key was found by hooking the key setup of the stock v1 program while it opened a
`.sfw` file (it is a native program with a Rijndael implementation, so the key is not a constant in the file).
The v1 models are named `SA33` (Axon Mini) and `SA81BHMW` (Axon Max) in the files. Details and the update
protocol are in `docs/hid-protocol.md` (sections 3.2d and 9).

## What is / isn't in the firmware

- ✅ **Full application firmware**: 6240 bytes from `0x0400` to `0x1C5F`.
  This is everything that goes into the chip's APROM.
- ❌ **Bootloader (LDROM, `0x0000..0x03FF`)**: lives in the chip, not in
  the `.sfm` file. Replacing it would need a hardware programmer for the
  chip (not identified yet), not our `.sfm` pipeline.

## Layout

```
Axon_Software_MK2_v1.1.2.exe         Stock programmer we reverse-engineered
decompiled/                          ilspycmd output tree (gitignored)
firmware/
  original/Axon_MAX_MK2_Servo_Mode.sfm   The original encrypted blob
  plaintext/Axon_MAX_MK2_Servo_Mode.hex  Decrypted firmware (extended Intel HEX)
  plaintext/*.header.bin                 16-byte .sfm header, for round-trip
  spec/sfm_format.md                 Container + crypto + plaintext spec
  disasm/README.md                   Shared chip ID + cross-cutting notes
  disasm/<name>/firmware.d52         3000-ish-line 8051 disassembly (register names unverified)
  disasm/<name>/firmware.ctl         d52's control file (code vs data decisions)
  disasm/<name>/summary.txt          header, erase map, flash range, embedded strings
  disasm/<name>/walkthrough.md       deep notes (Servo-Mode has the big one)
tools/
  sfm_decrypt.py                     .sfm → plaintext
  sfm_encrypt.py                     plaintext → .sfm  (byte-exact round-trip)
  d52                                patched 8051 disassembler
  sfr_n76e003_patch.txt              SFR-name patch applied by build_d52.sh
  build_d52.sh                       rebuild d52 from source + patch
  process_sfm.sh                     .sfm → firmware/{original,plaintext,disasm}/
```

## Quick start

```bash
# process one .sfm end-to-end (copies into firmware/original/, decrypts,
# disassembles, writes a summary).
tools/process_sfm.sh ~/Downloads/Axon_MAX_MK2_Servo_Mode.sfm

# edit firmware/plaintext/Axon_MAX_MK2_Servo_Mode.hex (patch bytes etc.)

# re-encrypt (header preserved so the stock flasher is happy)
tools/sfm_encrypt.py \
    firmware/plaintext/Axon_MAX_MK2_Servo_Mode.hex \
    /tmp/custom.sfm \
    --header firmware/plaintext/Axon_MAX_MK2_Servo_Mode.header.bin
```

Tools shell out to `openssl` and `gcc`; no Python dependencies.

## Keys / crypto (from `firmware/spec/sfm_format.md`)

| path | AES-128-CBC key | IV |
|---|---|---|
| `.sfm` (servo firmware) | `77 0B AC D9 28 01 CE 8A 30 2D A2 10 CD 24 8D 1F` | zeros |
| `.pcf` (program-card firmware) | `BB 76 D9 27 3E 64 EC 5D 71 63 AB D0 F2 92 FD 9F` | `F2 92 FD 9F 65 B8 71 1D 2D 32 94 EF 57 CB B6 81` |

Both are `PaddingMode.None` with a 16-byte opaque header prefix.

## For the programmer front-end

The hand-off boundary to the custom programmer app is `firmware/spec/sfm_format.md`.
The UART wire protocol between the PC and the servo (1024-byte chunks
with `0x04 0x81 …` command bytes) still needs documenting; that work
lives in the decompiled `ᜟ` (sfm) and `ᜏ` (pcf) handlers in
`decompiled/c.cs`.

## The programmer app (Rust)

The front-end now exists: a pure-Rust workspace (`crates/`) with a desktop app, a command line tool and a library, all
tested without hardware against recorded traffic. Build and run instructions, including a macOS / Linux test checklist:
`docs/app.md`.

The same program also runs as an **Android app** (USB host + the same window, stacked for a phone): `docs/android.md`.

The wire protocol that was still open above is now documented and implemented: the USB HID protocol and the complete
firmware update (challenge/key exchange, erase pages, data records, recovery of a servo that no longer answers) are in
`docs/hid-protocol.md`, section 9, with a recorded session in `docs/captures/`.
