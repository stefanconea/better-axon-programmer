# ESP32-S2 / S3 sniffer for the servo signal wire

Receive-only tools that were used to reverse-engineer the wire between the programmer and the servo (results: `docs/hid-protocol.md`
sections 3.2b to 3.2d, captures in `docs/captures/`). The ESP only listens, it never drives the line. Raw capture files are not kept in
the repo; the decoded frames are in `docs/captures/`.

## Wiring
- Signal wire -> ESP32 **GPIO4** (change `RX_PIN` in the sketch if your board differs). GND to GND. Power the ESP over its own USB only,
  never connect the servo's V+ to it, no LiPo battery.
- **MK2 servo: 3.3 V line**, a 4.7 kOhm series resistor is enough.
- **v1 servo: 5 V line**, use a **10k / 20k divider** (signal -> 10k -> pin, pin -> 20k -> GND). 5 V on the pin damages the chip.
- Tap the wire between the programmer and the servo.

## Sketches (Arduino IDE or arduino-cli, ESP32 core 3.3.x, board "ESP32S2 Dev Module", USB CDC On Boot: Enabled)
- `sniffer_uart/` (the useful one): two hardware UARTs on the same pin, default 57600 and 115200 baud, output
  `F <baud> <ms> <len> <hex>` per frame. Send `baud A B` over the serial port to change the speeds (v1: `baud 9600 115200`).
  `edges 1` also prints every edge (`E <cycle count at 240 MHz> <level>`), which is the only way to see the long low of a `00` byte at
  slow baud and the bootloader-entry low pulse; the 8192-entry ring overflows during a continuous firmware stream (`edge_overflow`
  in the status line), so keep edges off while recording a flash.
- `sniffer/`: first version, edge timestamps only, for working out the baud rate.
Upload: if it cannot start, hold BOOT and tap RESET (download mode). A "device does not exist" error at the end of an S2 upload is normal.

- `v1_drive_test/`: the sketch that talks to a servo (read-only identity and read requests, no writes), for working out what a home-made
  programmer needs. Commands over USB serial: `echo` (checks our own frame), `levels`, `baud N`, `mode hold|release`, `test`, `pulse N`
  (333 Hz pulse train plus a request every second). Wiring and results: `docs/hid-protocol.md` section 3.2e. Use a series resistor on
  GPIO5 (4.7 kOhm worked) and never connect a 5 V line to a pin without the 10k/20k divider.

## Scripts (`pip install pyserial` in a venv)
- `capture_uart.py COM11 seconds out.txt`: records the frames (sets `baud 9600 115200`, edges off). `capture_edges.py` the same with edges on.
- `decode_edges.py edges.txt 9600 [all]`: decodes an edge log offline into `FF FF 01 <len> ... <checksum>` frames.
- `analyze.py` / `capture.py` / `make_test.py` / `sweep_baud.py`: the first analyzer, a raw edge recorder, a synthetic test capture, and a baud sweep.

## Limits
A hardware UART drops the long low of a `00` byte at 9600 baud (`decode_edges.py` does not). Edge timestamps come from an interrupt with
1 to 2 us of jitter: fine up to 115200 baud for decoding offline.
