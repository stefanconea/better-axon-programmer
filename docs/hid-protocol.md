# Axon MK2 programmer: USB HID protocol (captured and checked against firmware)

Status: **draft, partly verified.** Captured from `Axon_Software_MK2_v1.1.2.exe` talking to a real
programmer and a MAX MK2 servo, then cross-checked against the servo firmware disassembly on the
`reverse-engineer-sfm` branch (`firmware/disasm/Axon_MAX_MK2_Servo_Mode/firmware.d52`).

Method: Frida hooks on `WriteFile` / `ReadFile` in the stock exe (raw logs not committed), plus a
direct HID replay with `hidapi` to confirm a read-back without the stock program.

## 1. Transport

| item | value |
|---|---|
| Device | USB HID adapter ("programmer"), product string `USBBootloaderV1.4` |
| VID / PID | `0x0473` / `0x13AA` |
| HID usage page | `0xFF00` (vendor), one interface |
| Report | ID `0x04`, **64 bytes** each way (`inLen = outLen = featLen = 64`, includes the ID byte) |
| I/O style | plain `WriteFile` and overlapped `ReadFile` on the HID handle (no Get/SetFeature seen in these flows) |

The adapter relays frames to the servo over a serial line. The servo side is a Dynamixel-1.0-style
protocol (section 4).

## 2. Frame layout (as seen on USB)

Request (host to adapter), 64 bytes, zero padded:

```
[0]=04  [1]=cmd  [2]=00  [3]=P1  [4]=P2  [5..]=data
```

Reply (adapter to host), 64 bytes:

```
[0]=04  [1]=01  [2..3]=status/echo  [4]=len-or-cmd  [5..]=data
```

`P1` is a start offset into the config block and `P2` is a byte count (firmware buffer offsets
0x45 and 0x46). Replies to a command arrive interleaved with the continuous telemetry replies from
the poll, so a client must match on the reply header and discard the rest.

## 3. Commands

| cmd | request | what it does | verified |
|---|---|---|---|
| `0x91` | `04 91` | adapter info at startup. Reply `04 01 00 00 00 22 00 de 02 b4 07 ed 07 f5 0c` | capture only (adapter firmware not available) |
| `0xB0` | `04 b0 00 01` | adapter setup at startup, sent once | capture only |
| `0xAF` | `04 af` | status poll, about every 30 ms. Reply is live telemetry, decoded in section 3.2: output pulse (bytes 5-6) and control source (byte 15) | capture; two fields verified on hardware |
| `0x8A` | `04 8a 00 00 04` | servo identity. Reply `04 01 22 22 8a 34 11 22 08`. The servo answers `06 00 34 11 <b> <c>`; `11 22 08` is the "AISV112208" firmware string | **firmware confirmed** (dispatcher `0x0935`) |
| `0xCD` | `04 cd 00 00 3b` | read config block. `P1` = start offset, `P2` = count, **clamped to 0x3B (59)** | **firmware confirmed** (`0x099E`) |
| `0xCB` | `04 cb 00 00 2c <44 bytes>` | write config block. `P1` start offset, count = frame length - 3, **clamped to 0x2C (44)**; `P1 + count` must be <= 0x2C. Reply echoes the written bytes | **firmware confirmed** (`0x0A4A`) |
| `0xAB` | `04 ab 00 00 00 <hi> <lo>` | **set servo position**: pulse width in microseconds, big-endian. Reply `04 01 00 ff 00 <hi> <lo>` (echo). See section 3.1 | capture (stock program, presets and slider) |
| `0xAC` | `04 ac 00 0b b8 05 dc 09 c4 01 f4 05 dc 0b b8` | **take control from the programmer joystick** (laptop control). Output starts at 1500 us. `0xAB` positions only move the servo after this. Looks like six 16-bit values 3000, 1500, 2500, 500, 1500, 3000 us; the meaning of the order is a guess. Reply echoes the payload | **verified on hardware**: the app's position control works after sending it |
| `0xA9` | `04 a9 81 <period hi lo>` (Auto Level 1..8) / `04 a9 00 00 00` (Manual) | **automatic sweep, the stock Mode dropdown** (`cbPPMAutoOrManual`). Auto Level n sends the period 5000, 4000, 3000, 2000, 1000, 600, 300, 100 for n = 1..8 (smaller = faster; unit unconfirmed); Manual ends the sweep. The stock handler sends it only while the Type is NORMAL and the program is connected, then waits up to 10 ms for a reply and ignores a timeout. Read from the stock program's decompiled code and **captured from the stock program on real hardware** (`0xAC` take-control first, then `04 a9 81 13 88` for Level 1, `04 a9 81 00 64` for Level 8, `04 a9 00 00 00` for Manual; reply `04 01 00 00 a9 ...` each time). Confirmed by the user in the stock window (Auto Level is the sweep speed, Manual ends it). **Not yet sent to hardware** by this app |
| `0xAD` | `04 ad 0f 32 64 96 <upper hi lo> <centre hi lo> <lower hi lo>` | the stock "Test" toggle's frame (decompiled array `4, 173, 15, 50, 100, 150, upper, centre, lower`; byte 2 really is `0f`; pulses from the signal type table, 1650 / 1500 / 1350 us for NORMAL). The stock program stops its identity poll timer, waits up to 400 ms for a reply, then watches status byte 24 (1 = running) and un-toggles by itself when it drops. It sends no cancel. Probably the "Signal Test" panel rather than the sweep (that is `0xA9`). **Not implemented, never sent** |
| `0xAA` | `04 aa 00 02` | mode switch (probably the Pulse source button, USB vs Joystick). Reply `04 01 00 00 aa` | capture only, trigger not confirmed |
| `0x5A` | Default button of the v1 and v2 programs, `04 5A 00 00 01` (section 3.2f) | **hidden**, see section 6 | firmware only, **never sent** |

Capture note (sweep session): in a 300 s stock-program capture there were 55 identity polls and 4172 status polls, and the identity polls stop once the stock program takes control (`0xAC`); this app does the same because identity requests reach the servo over the signal wire and made the automatic sweep stutter. (Inferred from counts, not from timestamps.)

Sequence seen: `91`, `b0`, then repeated `af` polls. When a servo appears the program sends `8a`
then `cd`. The Read button sends `8a`, `cd`. The Write button sends `cd` (a read first), then `cb`,
which the servo acknowledges.

### 3.1 Position control (`0xAB`)

Captured by clicking the stock program's pulse presets and dragging its slider (Pulse source
"USB"). The servo itself never sees `0xAB` or `0xAC`: its firmware only dispatches `8A`, `CD`,
`CB`, `5A`, so these two are handled by the adapter, which generates the pulse on the servo signal
wire.

| stock preset | bytes `<hi> <lo>` | pulse |
|---|---|---|
| 500 | `01 f4` | 500 us |
| 900 | `03 84` | 900 us |
| 1500 | `05 dc` | 1500 us |
| 2100 | `08 34` | 2100 us |
| 2500 | `09 c4` | 2500 us |

- Dragging the slider sends every intermediate value with no smoothing (seen: 506, 1892, 2313 us).
  A client should throttle (latest value wins).
- The stock UI range is 500..2500 us; this project clamps to that range.
- `0xAB` only drives the servo once the laptop has control, i.e. after `0xAC` (section 3.2).
- Unknown: whether the pulse keeps running after the host stops sending, and what `0xAA` changes.
  Do not assume the servo holds position without the program running.

### 3.2 Telemetry (`0xAF`) and control source

Reply: `04 01 00 00 af <b5> <b6> ... <b15> <b16> ...`. Decoded by moving the programmer joystick, then
taking control from the stock program, with the hook recording (capture of ~160 s):

| bytes | meaning | evidence |
|---|---|---|
| 5-6 (big-endian) | **output pulse in us**: the joystick position while the joystick has control (idle about 1515, sweeping 500..2500 as the joystick moves); after `0xAC` it is 1500 and then equals each `0xAB` value within 200 ms (2049, 2464, 1406, 1027) | captured |
| 15 | **control source: `0x02` = joystick, `0x01` = laptop** | flipped 02 to 01 at the instant `0xAC` was sent and stayed 01 for the rest of the capture |
| 9-10 (big-endian) | **supply voltage**: `(b9*256 + b10) / 4096 * 3.3 * 5.99` volts (12-bit reading, 3.3 V reference, 5.99 divider). Typical raw 996 = 4.81 V; 44,551 recorded frames give 3.5 to 4.9 V | formula read from the stock program's own code; checked against the stock window's 4.8 V |
| 13-14 (big-endian) | **current**: `(b13*256 + b14) / 4096 * 3.3 / 0.6` amps; the stock window shows 0 below 0.08 A and caps at 5 A. Highest recorded: raw 644 = 0.86 A | same |
| 16 | `03` = power good (the green dot beside the voltage in the stock window) | same |
| 7-8, 11-12, 17-18 | vary too (ranges seen: 900..1055, 219..639, 714..3364), not decoded | |
| 19.. | zero | |

Notes:
- With the joystick in control the stock program sends **no commands at all**; the programmer drives
  the servo itself and the host only reads telemetry.
- Telemetry is available even when no servo is attached to the programmer (use `0x8A` for servo
  presence: reply status byte `0x01` = servo answered, `0xFA` = no servo).
- Pressing the joystick on the programmer to take control back was observed to work with our
  client (the source flag returns to `02`, and the client re-takes control with `0xAC` before the next `0xAB`).

#### Hidden joystick zero mode (watched on the real v2 programmer with an MK2 servo, `crates/axon-hid/examples/v2watch.rs`)

Holding the programmer's joystick down lets the user steer the servo to a new zero. Telemetry byte 15 stays `0x02`
while the servo is steered (the output pulse follows the joystick, here from 1500 down to about 1455 us); when the zero
is stored byte 15 becomes **`0x83`**, the output goes back to **1500 us**, and it stays `0x83`. The servo's settings
changed in **exactly one byte**: address 0x17 (neutral, little-endian, 0x17..0x18) went 09 -> 17 (neutral 9 -> 23); nothing
else in the 59-byte block changed. So the programmer itself writes the neutral; no command from the software is involved.
The app reads the servo again when byte 15 turns `0x83` (after 0.4 s, retried while the neutral still reads as before)
and shows the new center. Not yet known: whether a second zero change passes through another value before `0x83` again,
and what ends the `0x83` state (pressing the joystick, in the simulator).

### 3.2b The wire between the programmer and the servo (watched with an ESP32-S2 on the signal line)

Everything above is the USB side. On the servo side the programmer talks **serial over the servo's single signal wire**:
**57600 baud, 8N1, idle high, 3.3 V logic**, half duplex. (Measured: the high level is 3.3 V; bit time 17.4 us.) The same
wire carries the 333 Hz servo pulse train (3 ms period, pulse 500..2500 us; 1500 us is exactly 50 % duty), which seems to
pause while a frame is exchanged (the edge capture has about 1 % fewer pulses than a continuous train; not verified). `docs/captures/servo-wire-uart.txt` holds 108 frames received on the ESP32's hardware UART; all of
them parse and all checksums are valid.

Frame, in both directions (Dynamixel protocol 1.0 style framing, with custom instruction codes):

```
FF FF  <id>  <len>  <body ...>  <checksum>
```

- `id` = `01` (the servo's address).
- `len` = the number of bytes after it, **including** the checksum.
- Request body: `<cmd> <P1> <P2> [data]`, which is exactly the HID frame's command and `P1`, `P2`, `data` (HID `04 <cmd> 00 <P1> <P2> data`).
- Reply body: `<status> [data]`, status `00` = ok.
- `checksum` = bitwise NOT of the low byte of `id + len + body`.

Seen (all checksums verified):

| what | wire request | wire reply |
|---|---|---|
| identity (HID `04 8a 00 00 04`) | `FF FF 01 04 8A 00 04 6C` | `FF FF 01 06 00 34 11 22 08 89` (status 00, data `34 11 22 08`; the HID reply is `04 01 22 22 8a 34 11 22 08`) |
| read settings (HID `04 cd 00 00 3b`) | `FF FF 01 04 CD 00 3B F2` | `FF FF 01 3D 00 <59 bytes> <chk>` (len 0x3D = status + 59 + checksum) |
| write settings (HID `04 cb 00 00 2c <44 bytes>`) | `FF FF 01 2F CB 00 <44 bytes> <chk>` (len 0x2F = cmd + P1 + 44 + checksum; **no count byte**, the length says it) | **none seen**: no frame follows (the HID echo is made by the programmer) |

Timing: the reply starts 3 to 5 ms after the end of the request; identity polls are about 1.24 s apart (our app's pace).
The write was captured with `axon-cli set` on a real MK2 servo (`docs/captures/servo-wire-write.txt`; Damping 120 -> 121
and back; checksums `B9` and `BA`). It starts 130 ms after the read it follows (the CLI's own read-then-write, through USB),
and the next read, 330 ms later, already returns the new value. The HID layer's P2 (the byte count, `2C`) is dropped on
the wire. Not seen yet: the `0x5A` frame, and what the programmer sends to enter the bootloader for a firmware update.

**Firmware update on the wire** (watched twice with `axon-cli flash` flashing the stock MAXMK2 Servo Mode image on a real servo; the
second time on the ESP32's hardware UART, `docs/captures/servo-wire-bootloader.txt`; the whole update takes 3 to 4 s and the servo
restarted with the same firmware):

- **Entry is not a serial command.** Nothing is sent at 57600 baud first. In the edge capture the pulse train stops, the signal wire
  is held **LOW for about 204 ms**, then goes high; about 1 ms later the bootloader's traffic begins. (Probably the servo is
  held in reset or power-cycled with that condition; not measured.)
- **The bootloader speaks 115200 baud 8N1** (bit time 8.7 us), twice the application's speed, with **no header and no checksum
  bytes**: the wire carries exactly the payload of the HID update frames in section 6.
  - ENTER (HID `04 80 04 01 02 03 04`): host `01 02 03 04`, servo `56 30 2E 33 08 22` ("V0.3", bootloader id `0822`).
  - CHALLENGE (HID `04 81 16 <22 bytes>`): host the 22 random bytes, servo 22 bytes. The servo's 22 bytes begin
    `F0 9D B4 CB E2 F9 A6 BD D4 EB 98 AF C6 DD F4 A1 B8 CF E6 FD AA C1`, the same device stream as in the HID capture, which
    is why the session key (`challenge XOR stream`) is derived the same way.
  - ERASE and DATA (HID `04 82 16 <22 bytes>`): host the 22 encrypted bytes (HID frame bytes 3 to 24), servo **one ack byte**:
    `0x55` for an erase, the record's checksum for a record. Erase frames start with `45` and records with `75`: the plain
    markers `0A` and `3A` XOR the first key byte `4F`. 411 frames (13 erases + 398 records) took 2.65 s, about 6.4 ms each.
  - FINISH (HID `04 83 ...`): not isolated in the capture.
- **After the update** the servo restarts; the application's identity polls (57600 baud, `FF FF 01 04 8A 00 04 6C`) were back
  about 3.5 s after the last bootloader frame.

An edge-timing capture (the first attempt) could not decode this: it lost 29494 of about 61000 edges at this rate, and a 1-2 us
interrupt jitter is too large at 8.7 us bits. The ESP32 sketch with two hardware UARTs (57600 and 115200 on the same pin) can.

### 3.2c The wire to a v1 servo (watched with an ESP32-S2 on the signal line of the v1 programmer)

The v1 programmer talks to an Axon v1 servo with **the same frame format as the MK2 wire (section 3.2b), only slower and at 5 V**:
**about 9600 baud 8N1**, idle high, **5 V logic** (measured on the real line; the sniffer needed a 10k / 20k divider). The frame is
`FF FF <id> <len> <body ...> <checksum>`, `id` = `01`, `len` counts everything after it including the checksum, checksum = NOT of the
low byte of `id + len + body`. A request body is `<cmd> <P1> [P2 | data]`, a reply body is `<status> [data]`.

Recorded in `docs/captures/servo-wire-v1.txt` (edges decoded offline at 9600 baud; every frame's checksum is valid):

| what | wire request | wire reply |
|---|---|---|
| identity | `FF FF 01 04 8A 00 04 6C` | `FF FF 01 06 00 03 21 01 08 CB` |
| read, first chunk (HID `04 cd 00 00 3b`) | `FF FF 01 04 CD 00 3B F2` | `FF FF 01 3D 00 <59 bytes> <chk>` |
| read, second chunk (HID `04 cd 00 3b 24`) | `FF FF 01 04 CD 3B 24 CE` | `FF FF 01 26 00 <36 bytes> <chk>` |
| write, first chunk (HID `04 cb 00 00 3b <59 bytes>`) | `FF FF 01 3E CB 00 <59 bytes> <chk>` | none |
| write, second chunk (HID `04 cb 00 3b 24 <36 bytes>`) | `FF FF 01 27 CB 3B <36 bytes> <chk>` | none |

- Reply timing: the servo starts its reply about 1.2 ms after the request ends. Identity polls come every 1.24 s (the app's pace).
- A write has **no reply frame** (as on the MK2 wire); the next read shows the new value. The count byte of the HID frame (`3B`, `24`)
  does not go on the wire for a write: the length says it. For a read the two parameters are the offset and the count.
- The captured write changed Sensitivity: the byte at address 0x0C went `40` (Low) to `10` (Ultra High), and the read after it
  showed `10`, which matches the Sensitivity encoding in the "v1 servos" table below (`(position + 1) << 4`).
- So an MK2 and a v1 servo differ on the wire only in **speed (57600 vs 9600 baud)** and **voltage (3.3 V vs 5 V)**; the framing,
  the checksum and the command codes (`8A`, `CD`, `CB`) are the same. The v1 programmer's HID layer adds the chunking (59 + 36 bytes).
- Capturing note: the ESP32's hardware UART drops the long low pulse of a `00` byte at this speed (zero bytes went missing from
  long frames); recording edges and decoding them offline does not.
- A v1 firmware update and the bootloader entry are in section 3.2d. Not seen: the USB (HID) side of a v1 update.

### 3.2d A firmware update on the v1 servo wire (watched with the ESP32-S2)

The v1 servo's bootloader speaks **the same protocol as the MK2's**, at **115200 baud 8N1** (the line is still 5 V), recorded in
`docs/captures/servo-wire-v1-bootloader.txt` while the stock v1 software (v1.0.5) flashed a real v1 servo (5.3 s, 448 lines):

- Enter: the host sends `01 02 03 04`, the servo answers `56 30 2e 33 08 01` ("V0.3" and `0x0801`; an MK2 sends `0x0822` there). It follows
  the last 9600-baud identity poll by about 0.1 s. **Entry**, from the edge log of two updates (`docs/captures/servo-wire-v1-entry.txt`):
  in normal operation the stock v1 software polls the identity about every 317 ms (a ~20 ms request/reply burst) and the programmer holds the
  line **low for about 286 ms** between polls. To enter the bootloader the line goes low once more, but this time it is released early:
  **83 ms low** in one capture, **130 ms** in the other, then about 20 ms of high, then `01 02 03 04` at 115200 baud. So the servo reacts to
  a low of at least ~80 ms (the MK2: about 204 ms) and no serial command is needed. The exact minimum was not measured.
- Then a 22-byte challenge and a 22-byte device stream, 13 erase frames (each acknowledged with `55`), and the record frames (23 bytes
  with the ack, 388 of them), like the MK2 update. The frame contents are encrypted; the first byte of a frame differs from the MK2
  capture (erase `59` instead of `45`, record `69` instead of `75`).
- **The USB (HID) side of a v1 update is the same as the v2's** (`docs/captures/v1-firmware-update-hid.txt`, stock v1 software, passive hooks):
  `04 80 04 01 02 03 04` (enter, reply `56 30 2e 33 08 01`), `04 81 16 <22 bytes>` (challenge, the programmer's reply carries the 22-byte
  device stream at bytes 5..26), `04 82 16 <22 bytes>` (13 erase frames for pages 0x0400..0x1C00 step 0x200, then 400 record frames) and
  `04 83 16 ...` (finish). The session key rule `challenge XOR stream` decodes the erase frames (`0A <page hi> <page lo>`) and the records
  (`3A <len> <addr hi> <addr lo> 00 <data> <chk>`). So the existing flasher's frames and sequence should work on a v1 programmer.
- **The `.sfw` file format** (found by hooking the key setup of the stock v1 program, a native Rijndael implementation): the key is
  **sixteen times `T` (0x54)**. The file is a 16-byte header block, **AES-128-ECB** of `<u32 LE length of the text> 'x' x 12`, followed by the
  text, **AES-128-CBC with a zero IV and the same key**, padded to 16 bytes. The text has the `.sfm` layout: `@0801SA33` (bootloader id
  `0801`, model: `SA33` for Mini, `SA81BHMW` for Max), 13 `$0400`..`$1C00` erase lines, the `:` data records, `:00000001FF`. The decrypted
  Mini Servo Mode file contains exactly the records recovered from the capture. `SfmFile::parse` in `axon-core` reads both formats.
- So a home-made programmer needs two speeds for a v1 servo: 9600 baud for the application protocol (3.2c), 115200 baud for the bootloader.

### 3.2e Talking to a servo with an ESP32-S2 instead of the programmer (read-only experiments)

`tools/esp32-sniffer/v1_drive_test/` sends the identity request (`FF FF 01 04 8A 00 04 6C`) from an ESP32-S2 (GPIO5 = TX, GPIO4 = RX)
and looks for the reply. It never writes and never enters the bootloader. Findings:

- **A v2 (MK2) servo answered**: `FF FF 01 06 00 34 11 22 08 89`, the same reply as to the real programmer (38 valid replies in 87 tries).
  What was needed, all together: 57600 baud; a **4.7 kOhm series resistor** between GPIO5 and the signal wire; the pin **keeps driving the
  line high (weakly, through the resistor) after the request** so that the servo can pull it low for its reply (the servo does not pull the
  line up: released, the line sits near 0 V); the **333 Hz pulse train** (1500 us high every 3 ms) running with the servo **powered up under
  it**; and the request sent **right after a high pulse** (sent after the low part plus a 2 ms idle-high gap, it got no reply). The first
  reply came a few seconds after the servo was powered.
- **Not enough on their own** (all with no reply): a single request with no pulse train, with the pin released after the request (the line
  then idles low and the servo's reply cannot be seen), and a bare 3.3 V drive without a pull-up.
- **A v1 servo did not answer** (0 of 86 tries with the same method at 9600 baud). Our drive reaches only about 2.8 V through the resistor
  (3.3 V with the resistor removed, no reply either), probably below what a 5 V servo takes as a high, and the real v1 programmer's line looks
  different (about 286 ms low between polls, a 5 ms high gap, then the request; no 333 Hz train seen). Not tried: a real 5 V pull-up with
  the ESP pulling the line low through a diode or transistor.
- The sketch's own frames were checked by reading them back on RX (`echo`): `FF FF 01 04 8A 00 04 6C` exact at 9600 and 57600 baud.
- So a home-made programmer for a v2 servo is plausible with a resistor-and-pull-up interface; a v1 servo probably needs a proper 5 V line
  driver.

### 3.2f The Default button (`0x5A`), v1 and v2

The stock v1 program's **Default** button (greyed out for a servo in CR Mode, so it exists for Servo Mode only) sends one frame:
**`04 5A 00 00 01`** (command `0x5A`, `P1 = 00`, `P2 = 01`; the bytes after it are stale and carry no meaning). The programmer
answers **`04 01 00 00 01 AA`**; with no servo attached it answered `04 5A 02 00 01` (status `02`). The program then reads the settings
block again (`04 CD` in two chunks) and shows the servo's **factory values**: after the reset the block started `3B D0 0B F6 82 82 80 03 00 3C 00 50 1E ...`
where it had `... 32 00 E9 10 ...` before. These are not the defaults the firmware image carries (the block right after a flash starts
`... 32 00 41 1E ...`), so the servo holds its own copy. Nothing else is written by the program. See
`docs/captures/v1-default-button.txt`.

**The v2 program has the same button** (found by capturing the stock MK2 program, `docs/captures/mk2-default-button.txt`). It sends the same
**`04 5A 00 00 01`** and the servo answers **`04 01 00 00 5A AA`** (status `AA`, as the firmware handler in section 6 predicts). Reading the
settings block before and after shows what it does to a real MK2 servo that had its Range edited: byte `0x02` `19` -> `64`, bytes `0x08`
and `0x09` `1E FA` -> `FF FF`, byte `0x11` `88` -> `9C`, and the counter at `0x18..0x19` goes `00` -> `01` (one more reset counted).
Everything else stays as it was. So the servo restores factory values for some fields, and `FF` means "unset" for others; the values
come from the servo's own copy (flash `0x1F90`), not from the firmware image. The stock program writes nothing else.

### 3.3 Start-up handshake

The stock program starts with `04 91` (reply `04 01 00 00 00 22 ...`) and `04 b0 00 01` (reply `04 01 00 00 b0 ...`) before
polling. Our client sends the same two frames when connecting.

## 4. Servo-side serial protocol (from firmware)

RX routine at `0x15C4` (called from the main loop at `0x0926`):

```
FF FF <id> <len> <instr> <params...> <checksum>
checksum = ~(sum of bytes from <id> through the last param)      (Dynamixel 1.0)
frame index must stay below 0x33; return codes: 0x40 timeout, 0x80 bad checksum, 0xC0 bad header
```

The instruction byte sits at buffer offset `0x44` and is dispatched against `8A`, `CD`, `CB`, `5A`.
Anything else is ignored. Errors end in a halt loop that waits for a reset.

## 5. Config block

The block mirrors **flash page 0x1C00** (XRAM `0x01..0x3B`). In frame terms:

`config address = frame byte index - 4`, so the first data byte of a read reply (index 5) is address `0x01`.

Verified anchors (read from the real servo, ASCII visible in the block):

| address | bytes | meaning |
|---|---|---|
| 0x21..0x2C | `30 30 30 30 2a 2a 2a 2a 2a 2a 2a 2a` | serial slot, `0000********` (**writable** via 0xCB) |
| 0x2D..0x2F | `14 08 19` | manufacture date, day / month / year: 20/08/25 (read only) |
| 0x30.. | `4d 41 58 4d 4b 32 ...` | model `MAXMK2` (read only) |

Fields mapped by changing one control and diffing the written block (servo restored afterwards).
`idx` is the index in the 64-byte frame; baseline values are from the test servo.

| control | idx | addr | baseline | observed |
|---|---|---|---|---|
| Damping Factor | 6 | 0x02 | `78` (120) | slider to `2c` (44) |
| Sensitivity | 7 | 0x03 | `19` | Low `96`, Medium `64`, High `32`, Ultra High `19` |
| PWM Power | 11 | 0x07 | `f8` | 97.3% = 248/255; slider to `87` |
| Soft Start | 15 | 0x0B | `ff` (Level 11) | **Levels 1..10 are stored as the level itself, Level 11 as `0xFF`**; read from the stock program's own code (dropdown index + 1, except the last entry) and matches both values seen on real servos (`ff` = Level 11, one level down = `0a`). Other bytes (0, 11..254) are not producible by the stock window |
| Over Load L1/L2/L3 percent | 17, 18, 19 | 0x0D..0x0F | `ca` `73` `52` | 79% / 45% / 32% = value/255 |
| Over Load L1/L2/L3 time | 20, 21, 22 | 0x10..0x12 | `34` `68` `88` | 4.0 / 8.0 / 10.5 s = seconds x 13 |
| Right range ("R") | 13 | 0x09 | `f2` (242) | UI value = raw byte; the stock window clamps to 10..255 (its L and R number boxes are built with Minimum 10, Maximum 255, read from its code; a zeroed block shows 10) |
| Left range ("L") | 14 | 0x0A | `fa` (250) | same as R |
| Center ("Neutral") | 21-22 | 0x17..0x18 | `fe ff` (-2) | **signed 16-bit little-endian**; `00 00` = 0; the +/- buttons change it by 1 step; true limit unknown (stock gauge about +-90) |
| flags | 25 | 0x15 | `23` | bit 0 Inversion; bit 4 / bit 7 signal type (below); bits 6 and 3 Lose-signal behaviour (below) |
| signal type byte | 23 | 0x13 | `dc` | `dc` for SANWA SR, `8f` for FUTABA UR (below) |
| flags 2 | 31 | 0x1B | | bit 0 = startup beep on/off (the stock window's speaker icon, `picBeep`) |

**Flag bits, read from the stock program's write routine** (the code that builds the block from the window, strings
decoded; it agrees with every value seen in our one-control-at-a-time sweeps). `b15` is byte 0x15:

| window control | what it writes |
|---|---|
| Inversion | `b15` bit 0 set when on, cleared when off |
| FUTABA SR | `b15` bit 4 set, bit 7 cleared (byte 0x13 untouched) |
| SANWA SR | `b15` bit 7 set, bit 4 cleared, **0x13 = `dc`** |
| FUTABA UR | `b15` bit 7 set, bit 4 cleared, **0x13 = `8f`** |
| Lose-signal dropdown: Release | `b15` bits 6 and 3 both cleared |
| Lose-signal dropdown: Keep Position | `b15` bit 6 set, bit 3 cleared |
| Lose-signal dropdown: Go Neutral Position | `b15` bits 6 and 3 both set |
| Beep icon | byte 0x1B bit 0 set when on, cleared when off |

So SANWA SR and FUTABA UR look the same in 0x15 and differ only in 0x13. The stock program only writes 0x13 when
SANWA or FUTABA UR is chosen, which is why un-toggling FUTABA UR in our sweep did not restore it. The Lose-signal
dropdown is the control labelled "Lose PPM" in the sweeps.

### 5.1 The remaining stock-window controls, read from its code

Most of the controls that did not change the block in our sweeps are **not servo settings at all**:

| stock control | what it really is |
|---|---|
| Type dropdown (`cbPPMType`) | the **programmer's own output signal type**: picks a row of the table below. Sets the min / max / preset pulse buttons and the "Refresh rate" / "Freq" labels. It writes nothing to the servo |
| Mode dropdown (`cbPPMAutoOrManual`) | Manual, or Auto Level 1..8: starts / ends the programmer's automatic sweep and sets its speed, command 0xA9 above |
| "Test" toggle (`togLowReturn`; there is no "Slow Return" setting) | sends command 0xAD above (not the sweep; purpose unconfirmed) |
| Stepping + / - (`cbStepingAdd/Sub`, label "2us") | client side only: moves the output pulse by the step, like a mouse nudge |
| Refresh rate / Freq / Min ppm / Max ppm labels | display only, from the type table |
| ProPTL (`tbProPTL`) | reads and writes byte 0x10, the same byte as Over Load L1 time; legacy or hidden control, nothing new |

Signal type table of the stock program (period in us, centre, max, min, and the preset buttons; the last two numbers are the
upper / lower pulses sent in command 0xAD). Note the fast radio systems use **much smaller pulse values than 500..2500 us**:

| name | period | refresh | min | centre | max | presets | 0xAD upper / lower |
|---|---|---|---|---|---|---|---|
| NORMAL | 20000 (20 ms) | 50 Hz | 500 | 1500 | 2500 | 900, 2100 | 1650 / 1350 |
| SANWA_SHR | 2600 | 384 Hz | 900 | 1500 | 2100 | 1000, 2000 | 1650 / 1350 |
| SANWA_SSR | 2600 | 384 Hz | 45 | 300 | 555 | 105, 500 | 450 / 150 |
| SANWA_SUR | 1300 | 769 Hz | 45 | 300 | 555 | 105, 500 | 450 / 150 |
| SANWA_SXR | 650 | 1538 Hz | 45 | 300 | 555 | 105, 500 | 450 / 150 |
| FUTABA_SR | 1200 | 833 Hz | 446 | 760 | 1076 | 500, 1000 | 910 / 610 |
| FUTABA_UR | 600 | 1666 Hz | 40 | 200 | 360 | 80, 300 | 350 / 50 |
| FS_SFR | 1000 | 1000 Hz | 200 | 500 | 800 | 300, 700 | 650 / 350 |
| FS_SR | 1300 | 769 Hz | 450 | 752 | 1052 | 500, 1000 | 902 / 602 |
| POT | 3000 | 333 Hz | 1000 | 1500 | 2000 | 1000, 2000 | 1650 / 1350 |

(`FS_` is probably Futaba/Sanwa. The stock window shows only the first 9 rows in the Type dropdown.)

**Two more real settings, behind a licence check.** The stock program has a second small window, internally named
`customsuper`, with two sliders:

| slider | address | notes |
|---|---|---|
| MinPower | 0x08 | raw byte 0..255, no scaling formula (unlike e.g. Over Load percent, which divides by 255) |
| SysAmp | 0x01 | same: raw byte 0..255, no scaling formula |

Holding Shift while clicking Read does **not** open this window by itself: on its own it only prints `SN:<base64>` to the
log, which is a machine ID built from two hardware serials (decodes to text of the form `<cpu id>-<disk id>`). The window
only opens if a `license.dat` file next to the exe holds the MD5 hash of `<cpu id>-<disk id>-ABCYGDKTY` (the code's
"normal" token; its "super" token is a dead end that just prints the word "super" to the log and does nothing else).
The stock program's lock is left alone: our app does not read or check `license.dat` (the user reports the file came
from the manufacturer, AGF RC). The two values' ranges and electrical meaning are still unknown, and the vendor chose to
restrict them. Ordinary writes keep whatever values the servo holds, because only fields the user changed are written;
the one place that can change them is the Manufacturer section described below.

**If the window is ever opened** (for inspection only): the OK button only hides the window; nothing is sent at that
point. But these two bytes are *always* part of what the stock program's main Write button sends, whether or not this
window was ever opened — it just holds whatever was last read from the servo until a slider is dragged. So opening the
window and only looking is safe; dragging a slider and then pressing the main Write button is not, since it would send
an unknown value to the servo. Outside the Manufacturer section below, treat these two fields exactly like the fully unknown bytes: read-only, never set.

**The Manufacturer section of our app.** Menu bar > Manufacturer > *Unlock manufacturer settings...* shows three warnings
in a row (the first says they are untested, unknown and can permanently damage the servo; the next two get sillier);
only the last one unlocks, and the app is locked again at every start. Unlocked, the left column shows MinPower and
SysAmp as raw 0..255 numbers with a `*` on a changed one. They are held in their own state, not in `EditableSettings`,
so ordinary Write, opening a settings file and saving one never change them (`ConfigBlock::set_min_power` /
`set_sys_amp`, and a test that an ordinary Write leaves both bytes alone). A Write that carries them names each value in
one more confirmation and sends only the byte(s) changed; locking again discards edits not yet written. **This has not
been tried on a real servo.**

**Bytes the stock program only passes through** (read into its structure and written back unchanged, no control edits them):
0x04..0x06, 0x0C, 0x14, 0x16, 0x19..0x1A, 0x1C..0x20. The stock write sends the whole structure back, so these keep their values.

## 6. Hidden and noteworthy behaviour (firmware)

1. **`0x5A` (the Default button, section 3.2f).** Handler at `0x0B08`. It copies
   44 bytes from **code flash `0x1F90..0x1FBB`** (outside the shipped image `0x0400..0x1C5F`) into
   the config area, increments a 16-bit counter at config addresses `0x18..0x19` (XRAM
   `0x19..0x1A`), saves, and replies with status `0xAA`. Confirmed as the "Default" button by a capture of the
   stock program (section 3.2f): on a real servo it restored only some bytes and left `FF` in others.
2. **Every `0xCB` write erases and reprograms flash page `0x1C00`** (save routine `0x1894`).
   Flash endurance is limited, so never write on every UI change.
3. **The serial number is writable** (addresses 0x21..0x2C fall inside the 0x2C write window).
   The model string and date are not writable by this command.
4. Unknown instructions are silently ignored.

## 7. Open points and cautions

- The adapter's own firmware (`.pcf`) is not in the repo. Commands `91`, `b0`, `af` and the exact
  HID-to-serial mapping (which request byte becomes which serial field) are inferred, not verified.
- Chip ID: `reverse-engineer-sfm` names the MCU a Nuvoton N76E003. Some disassembled accesses
  (`IPH` written with `A5`/`F1`, `IAPTRG` written with `02`/`12` around every reply) do not look
  like a standard N76E003 IAP/TX sequence. The protocol conclusions above do not depend on the
  chip, but **confirm the part before flashing any custom firmware.** (A custom startup sound has since been flashed to
  a real MAX MK2 without knowing the part, by reusing only code and register writes the stock firmware already
  performs: `firmware/mods/startup_sound/`. See also `firmware/disasm/README.md`, "Chip: not identified".)
- Test servo: model `MAXMK2`, firmware `AISV112208`, date 2025/08/20. One test (FUTABA UR) left a
  byte changed and had to be restored by replaying a captured frame. Always capture the block
  first (`04 cd 00 00 3b`) so any experiment can be undone.

## 8. Minimal reference client (Python + hidapi)

```python
import hid

d = hid.enumerate(0x0473, 0x13AA)[0]
h = hid.device()
h.open_path(d["path"])

def frame(cmd, p1=0, p2=0, data=b""):
    f = bytes([0x04, cmd, 0x00, p1, p2]) + data
    return f + bytes(64 - len(f))

h.write(frame(0xCD, 0, 0x3B))                    # read config block
for _ in range(40):
    r = h.read(64, 300)
    if r and r[:5] == [4, 1, 0, 0, 0x3B]:        # skip 0xAF telemetry replies
        block = bytes(r[5:64])                    # block[0] is address 0x01
        break
```

## 9. Firmware update (decoded and implemented)

Decoded from captures of the stock program (UPF button) flashing `Axon_MAX_MK2_Servo_Mode (3).sfm`
(`ASSV32 07/07/25`) plus the decompiled C# of its update handler. Raw frames of one session:
`docs/captures/firmware-update-servo-mode.txt`. The key rule and the frame layout were checked
against **three separate sessions** (different random challenges, different device streams), and our
frame builder reproduces all 411 captured data frames **byte for byte** (`tests/.../UpdateTests.cs`).
The code is `src/Axon.Protocol/Update/`.

### 9.1 The `.sfm` file

16-byte opaque header, then AES-128-CBC (no padding, zero IV, key in `firmware/spec/sfm_format.md` on
`reverse-engineer-sfm`). The decrypted text (CRLF lines, zero padded) is:

```
@0822MAXMK2          bootloader id (4 hex digits, "0822") + model name
$0400                13 erase-page commands: 0x0400, 0x0600, ... 0x1C00 (0x200 apart)
:10199A00FFFB...     Intel-HEX data records, at most 16 data bytes each, in file order
:00000001FF          end of file
```

### 9.2 Session

All frames are 64 bytes, report ID `04`. The host waits for each reply before sending the next frame.

| step | host sends | device replies |
|---|---|---|
| 0 | **`04 ac 00 00 00 00 00 09 c4 01 f4 05 dc 0b b8`** (pulse setup with the first two values zero) | echo |
| 1 | `04 80 04 01 02 03 04` | `04 01 00 01 80 'V0.3' 08 22 ...`: bootloader version text, then its id `0822` |
| 2 | `04 81 16 <22 random bytes>` (the challenge) | `04 01 00 <ch0> <ch1> <22 stream bytes at 5..26>` |
| 3 | one **erase frame** per `$XXXX` line (13) | echo, byte 5 = `0x55` |
| 4 | one **record frame** per `:` data line (398), in file order | echo, byte 5 = the record's checksum |
| 5 | `04 83 16 00 00 ff 55 aa` | echo (bytes 5..7 = `ff 55 aa`) |

After step 5 the servo reboots; the stock program polls `04 8a` until it answers (about 8 s).

**The `0x80` check.** Before step 2 the stock program compares the image's `@0822` with the id in the
reply, and the model (`MAXMK2`) with the servo's model from its config block. Either mismatch gives
"firmware is incorrect" and it sends `0x83` immediately; nothing is written. Our flasher does the same
(bootloader id mismatch aborts before any erase; model is checked by the app).

### 9.3 Session key

`key[i] = challenge[i] XOR reply[i + 5]`, for i = 0..21 (22 bytes). The device decides the stream in its
reply (it differed between sessions for the same challenge), so a recorded session **cannot be
replayed**: a verbatim replay was tried and stopped at the challenge reply, before any data frame.

### 9.4 Data frames (`0x82`)

```
04 82 16 | 22 bytes = plaintext XOR key | 39 random bytes
```

Plaintext (22 bytes):
- **erase** (`$XXXX`): `0A hi lo` then 19 random bytes. Ack byte 5 is `0x55`.
- **record** (`:` line): `3A` then the record bytes (length, address hi, address lo, type 00, data, checksum),
  then random padding up to 22 bytes. Ack byte 5 is the **record's checksum byte**. A 16-byte record fills the
  22 bytes exactly.

The ack echoes bytes 3, 4 and 6..63 of the frame; only byte 5 differs. The stock program retransmits a
frame when the ack byte is wrong (seen in one capture); our flasher retries up to 3 times, then aborts.

### 9.5 Recovering a servo that does not answer

The servo's own firmware does not handle `0x80..0x83` (it only dispatches `8A`, `CD`, `CB`, `5A`), so the
programmer must put the servo into its bootloader itself. A servo whose firmware hung (or was damaged)
can therefore still be flashed **if its bootloader is intact**. The stock program refuses UPF when no
servo answers (`04 fa` to `8A`, and `04 cd 02 00 3b` to the config read). On a servo that had stopped
answering after a power cycle, patching those two replies inside the stock process (Frida) made it
accept UPF, and the normal flash brought the servo back. Our app's **Recover** button does the same without
any patch: it skips the servo checks and starts at step 1.

### 9.5b Step 0 is required (found on real hardware)

The stock program sends the `04 ac` frame with its first two values **zero** right before every `0x80`.
It seems to switch the programmer's pulse output off so the signal wire is free for the update. Our
first flasher left it out: enter and challenge worked, but the first erase frame got a garbage ack
(`0x9C`, `0xB7`, different each time) instead of `0x55`, and the programmer then stopped answering until
it was replugged. With step 0 added the flash worked on a real MAX MK2 (flashing the same image that was
already on it). The frame with non-zero values (`0b b8 05 dc ...`) is the different "take control" frame.

### 9.6 Safety notes

- **The bootloader is never erased.** An update may only touch the application area **0x0400..0x1DFF**, the range used
  by all four vendor images (MAX / MINI, Servo / CR; the last page erased is 0x1C00..0x1DFF), and erase pages must start
  on a 0x200 boundary. Everything below 0x0400 is the bootloader: it is not in any `.sfm`, and it is what lets the
  programmer re-flash a servo that no longer starts. The rule is checked when a file is loaded and again by the flasher
  before it sends a single frame, so even a hand-built image is refused with nothing sent (`SfmFile::check_flash_range`).
  A custom firmware that needs more space than the vendor range would need this limit raised on purpose.
- The image covers flash `0x0400..0x1C5F`, which includes the settings page at `0x1C00`: a flash rewrites the
  settings and the serial/model slots from the file.
- From the first erase frame on, the old firmware may be gone. If an update stops midway, flash again.
- Never poll the servo (`8A`) during an update. The app pauses its monitor for the whole flash.
- Polling `8A` faster than the stock rate (about once per 1.2 s with a servo present) is suspected of hanging
  a servo's firmware; the firmware has error paths that end in an endless loop.

Derived readings (as the stock window computes them, from its own code): power = voltage x current; **Peak Current** and
**Peak Power** are the largest values seen so far (tracked in software, not in the telemetry); the ammeter needle sits at
`-53 + current * 21.2` degrees (0 A at -53, 5 A at +53).

## v1 servos (older Axon servos, "AXON PROGRAMMING SOFTWARE v1")

v1 servos have their own programmer: USB **VID 0x0471**, PID 0x13AA (the v2 / MK2 programmer is VID 0x0473). It uses
the same 64-byte report-4 frames, with these differences. Frames are **captured** from the stock v1 program (v1.0.5) on
a real v1 programmer and servo (`docs/captures/v1-read-write.txt`); the meaning of the bytes is **read from the stock
v1 program's code** (a native C++Builder exe, disassembled: its block-to-window routine at 0x404B28 and its
window-to-block routine at 0x405518). Implemented in `crates/axon-core/src/v1.rs`.

| step | request | reply | notes |
|---|---|---|---|
| hello | `04 91 00 00 20` | `04 01 00 00 20 01` | v2 sends `04 91 00 00 00`; the v1 program sends no `0xB0` init |
| identity | `04 8a 00 00 04` | servo: `04 01 00 01 01 <4 bytes>` (`03 21 01 08` on the captured servo); none: `04 01 fa 00 01` | the stock v1 program polls about every 0.31 s; this app polls every 1.2 s |
| read | `04 cd 00 00 3b`, then `04 cd 00 3b 24` | `04 01 00 <offset> <count> <data>` | 95-byte block in two chunks: 59 bytes at 0, 36 at 0x3B. Without a servo: `04 cd 02 ...` |
| write | `04 cb 00 00 3b <59 bytes>`, then `04 cb 00 3b 24 <36 bytes>` | echo `04 01 00 <offset> <count> <data>` | the stock program writes the whole block after reading it |

Telemetry (`0xAF`) was never sent by the stock v1 program and is not used for v1.

**Timing (measured on real hardware with `crates/axon-hid/examples/v1probe.rs`, read-only):** the v1 programmer needs a
pause between a reply and the next request. A read sent about 1 ms after the previous reply was refused
(`04 01 02 3b 24 ...`, status 0x02), and from then on every settings request was refused until the servo was unplugged
and plugged back in. With 40 ms before every request, two full read rounds and identity polls all worked. The stock
v1 program leaves 30..80 ms; this app keeps 50 ms (`v1::REQUEST_GAP`). The v1 programmer also finds the servo only when
it is plugged in after the software has connected (identity answers `fa` until then).

v1 settings block, read from the stock v1 program's code (both directions; implemented in `v1::V1Settings`):

| setting (stock window) | bytes | encoding |
|---|---|---|
| Sensitivity (slider labelled "Deadband:") | 0x0C | `(position + 1) << 4`, position 0..3 = Ultra High, High, Medium, Low; read: n = byte >> 4, position = n - 1 if n > 1 else 0 |
| Range ("Servo Angle", 1..255) | 0x04, 0x05 | the value in both; read from 0x04 |
| Middle Position ("Servo Neutral", -127..127) | 0x06 | value + 0x80 |
| Max Power (100..255, shown as value * 100 / 255 %) | 0x11, 0x12, 0x13; 0x0F | the value in all three; 0x0F = value - 20. Read from 0x13 if byte 0x26 bit 0x40 is set, else 0x12 |
| Damping Factor (50..600) | 0x0A-0B, 0x27-28, 0x29-2A, 0x2B-2C | big-endian in all four. Read from 0x27-28 if byte 0x26 bit 0x40, else 0x0A-0B |
| Soft Start | 0x25 bit 0x10 | on / off |
| Inversion | 0x25 bit 0x02 | when it changes, bit 0x01 is flipped too (capture: 0x81 -> 0x82) |
| Lose PPM Protection | 0x25 bits 0x60 | Release: 0; Keep Position: 0x40; Go Neutral Position: 0x60 |
| Narrow Band | 0x25 bit 0x08; 0x00-0x03 | `19 1F 0A C4`; shown as "PPM Range: 450~1050 us" |
| SANWA SSR | 0x25 bit 0x04; 0x00-0x03 | `0B 3E 03 1C`; shown as "PPM Range: 130~470 us" |
| PPM Range (standard signal; slider hidden in the stock window) | 0x00-0x03 | 500~2500 us `3B D0 0B F6`, 900~2100 us `32 3E 15 88`, 1100~1900 us `2D 75 1A 51`; read: (b0 * 256 + b1) * 0.16326531 > 2450 / > 2005 |
| Over Load Protection | 0x25 bit 0x80 | levels are written only when it is on |
| Over Load level 1 / 2 / 3 power (29..100 %) | 0x35 / 0x37 / 0x39 | round(percent * 255 / 100); read byte * 100 / 255 |
| Over Load level 1 / 2 / 3 time (0..10.5 s) | 0x36 / 0x38 / 0x3A | round(seconds * 9.8039216); read byte * 0.102 s |
| (unknown) | 0x40.. | printable text, `SA81BHMW` on the captured servo (probably its name) |

Two writes in the capture are reproduced byte for byte by this encoding (tests): Inversion on (0x25 0x81 -> 0x82) and
Damping 80 -> 185 (0x0B, 0x28, 0x2A, 0x2C 0x50 -> 0xB9; the capture comment called this Max Power at first, it is Damping).

After the Damping write in the capture the servo stopped answering identity requests; it answered again after being
re-plugged (the v1 programmer finds a servo only when it is plugged in after the software connected). The app
re-encodes only the settings that were changed and writes every other byte back as read.

### AGFRC servos through the v1 programmer

The AGF programmer software (`agfproggramer.exe`, a native C++Builder program; read from its code, not captured) talks
to the same v1 programmer with the same frames: `04 <cmd> <address hi> <address lo> <count>`, at most 59 bytes per
frame, 25 ms before every request. It picks the settings layout from the identity reply (bytes 5 and 7 = the first and
third of the four identity bytes): `03 .. 01` = Axon v1 (95-byte block), `33 .. 01` = AGFRC (43-byte block), `04 .. 01`
and `02 .. 01` other servos, anything else a 22-byte layout read differently.

An AGFRC servo (identity `33 32 01 02` on the probed servo) is read with one request, `04 cd 00 00 2b`, answered
`04 01 00 00 2b <43 bytes>` (probe on the real servo, twice). A 59-byte read is answered with status 0x04. The 43
bytes are laid out like the first 43 bytes of the v2 (MK2) block (byte `i` = v2 address `i + 1`): the AGF program's
read routine for it (0x4084b8) uses the same bytes and bits as the v2 stock program for damping (0x01), PWM power
(0x06), soft start (0x0A: 1..10, 0xFF = 11), right / left range (0x08 / 0x09), neutral (0x16..0x17, signed), Over
Load (0x0C..0x11), and the flags at 0x14 (signal type with 0x12, inversion, lose signal). The difference: Sensitivity
(0x02) is a plain number, 5..100 in the AGF window. Printable text at 0x22.. (`A50BHLW*`).

Writing, **captured** from the AGF program on the real servo (`docs/captures/agfrc-read-write.txt`): it reads first,
then writes **24 bytes** (0x00..0x17) in one frame, `04 cb 00 00 18 <24 bytes>`, echoed `04 01 00 00 18 <24 bytes>`
(status 0). Byte 0x19 (not written) counts writes: 03 -> 04. A 43-byte write (`04 cb 00 00 2b`, this app's first
try) was refused with status 0x02, after which the programmer lost the servo until it was re-plugged; nothing was
written. (An earlier note here, from reading the code, said the AGF program writes 95 bytes: that routine was its
file save, not the servo write.) This app now writes like the AGF program: the 24 bytes, with only the changed settings
re-encoded (v2 encoders, compared field by field with the AGF program's write routine 0x40ad80; Sensitivity = byte
0x02, 5..100), checks the echo, reads back and requires the 24 bytes to match. Every setting it offers lies in them.
**Confirmed on the real AGFRC servo:** a Soft Start change written by this app was accepted (echo and read-back matched). Over Load time is stored as seconds x 13 (v2) where the AGF program uses x 12.987, so a changed
time can land one step apart. Bytes 0x00, 0x18 and 0x19 (written by the AGF program, probably OCP / OTP) are never
touched.

The AGF program on an Axon v1 servo (95-byte block) writes Sensitivity as the raw slider value (5..100) into 0x0C, and
Soft Start as a level in byte 7 plus bit 0x10 of 0x25 for levels 1..10, while Level 11 clears bit 0x10 (Soft Start
off). The Axon v1 program only changes bit 0x10 and offers Sensitivity as 0x10 / 0x20 / 0x30 / 0x40.

**AGFRC servo on the v2 (MK2) programmer:** a read-only probe (`crates/axon-hid/examples/v2probe.rs`) on the v2
programmer (`USBBootloaderV1.4`) got normal replies to hello and init, but every identity request answered
`04 fa 00 22 8a` (no servo) for 60 s, also after the AGFRC servo was plugged in. So the v2 programmer does not reach an
AGFRC servo (not tried: plugging the servo in before the probe started). AGFRC servos go through the v1 programmer.
