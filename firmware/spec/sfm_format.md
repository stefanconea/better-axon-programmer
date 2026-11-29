# `.sfm` — Axon MAX MK2 Servo-Mode firmware file

Recovered by reverse-engineering `Axon_Software_MK2_v1.1.2.exe` (the stock
"Axon Software MK2" flasher). Dotfuscator-obfuscated .NET (C# / .NET
Framework 4.5.2 / Windows Forms). Decompiled with `ilspycmd`, the string
literals were decoded with the standard Dotfuscator per-method XOR stream
cipher, and the firmware-loader handler `ᜟ` was followed from the
`OpenFileDialog` → `File.ReadAllBytes` call all the way through the AES
decrypt to the UART-upload loop.

## Container layout

```
+---------+----------------------------------------------+
| offset  | content                                      |
+---------+----------------------------------------------+
| 0..15   | 16-byte header (not consumed by the loader — |
|         | the stock software skips it unconditionally) |
| 16..end | AES-128-CBC ciphertext, no padding,          |
|         | total length is a multiple of 16             |
+---------+----------------------------------------------+
```

- Total file size on disk is always `16 + n*16` bytes.
- First 16 bytes of the sample we have are
  `e4 4d 6b ee 80 05 72 a1 99 f3 0b 27 c8 c9 ee 10`.
  Stock flasher does not read them for the Servo-Mode path; we treat them
  as an opaque "magic" header and preserve them on re-encrypt.

## AES parameters (for the `.sfm` / Servo-Mode path only)

| Field     | Value |
|-----------|-------|
| Algorithm | AES-128 |
| Mode      | CBC |
| Padding   | `PaddingMode.None` |
| Key       | `77 0B AC D9 28 01 CE 8A 30 2D A2 10 CD 24 8D 1F` |
| IV        | `00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00` |

(Decimal form of the key as it appears in IL: `119, 11, 172, 217, 40, 1, 206, 138, 48, 45, 162, 16, 205, 36, 141, 31`.)

> The `.pcf` (Program-Card Firmware) path uses a different key/IV pair.
> They are recorded in `pcf_format.md` for completeness.

## Plaintext (what you get after decrypting bytes 16..end)

UTF-8 text, split by the loader on `\r\n` and `\n`. Three kinds of line:

1. `@VVVVMMMMMMM`  — exactly one, first line.
   - `VVVV` is a 4-digit version/build tag (`0822` in our sample).
   - `MMMMMMM` is the model string (`MAXMK2` in our sample).

2. `$XXXX` — flash-page / erase-sector markers. The stock firmware
   uploader walks these before the Intel-HEX records and asks the MCU
   to erase each named page. In the sample we see `$0400`, `$0600`, …,
   `$1C00` (every 0x200 bytes from 0x0400 to 0x1C00 inclusive).

3. `:LLAAAATTDD...CC` — standard **Intel HEX** records. Our sample uses
   only record types `00` (data) and `01` (EOF).

Occupied flash range in the sample: `0x0400 .. 0x1C5F` (6240 bytes). The
machine code has the shape of an 8051 program (`75 18 00`, `75 19 00`,
`E4 F5 17`, `12 ...` LCALL, etc.), which lines up with the hint `MAX MK2`
being an 8051-class servo controller.

## Reconstruction / rebuild workflow

1. `tools/sfm_decrypt.py Axon_MAX_MK2_Servo_Mode.sfm out.hex` → the plaintext
   above.
2. Edit `out.hex` (change `@` line model string, patch Intel HEX records,
   adjust `$` erase map as needed).
3. `tools/sfm_encrypt.py out.hex new.sfm` → wraps the plaintext back up
   with the same 16-byte header and the same AES key/IV so the stock
   `Axon Software MK2` programmer will accept and flash it.

Zero-pad the plaintext to a multiple of 16 bytes before re-encrypting
(the encrypt helper does this for you by appending `\n` bytes).

## Provenance

- Programmer: `Axon_Software_MK2_v1.1.2.exe`, SHA-256
  `91360bfd1683871625c6c9542cfdf76fa7566608e1a7cd3c1280d1fe836bedf4`.
- Firmware: `Axon_MAX_MK2_Servo_Mode.sfm`, SHA-256
  `2ac8e4541a90ff28e447f65cd6b39f6fe7e4d27a01f542c3944d496d3b5b1d77`.
- Decrypt verified: first 24 bytes of plaintext are the literal ASCII
  `@0822MAXMK2\r\n$0400\r\n$0600\r\n`, and the trailing line is the
  Intel-HEX EOF record `:00000001FF`.
