# Axon Programmer (Rust)

A cross-platform replacement for the stock "Axon Software MK2" servo programmer. Pure Rust, no .NET.
Meant to run on Windows, Linux and macOS. Real USB has only been tried on Windows; the code builds and passes its tests on
all three in CI (GitHub Actions). See the checklist at the end.
The earlier C# / Avalonia version lives on the `avalonia-app` branch for reference.

```
crates/axon-core   protocol, settings block, telemetry, firmware (.sfm) parsing and flasher, simulated device.
                   No I/O: everything here is unit tested without hardware.
crates/axon-hid    the real USB link to the programmer (hidapi), VID 0x0473 PID 0x13AA
crates/axon-cli    command line: info, dump, pulse, bootprobe, flash
crates/axon-gui    desktop app (egui): settings, travel gauge, position control, flash and recover
docs/              hid-protocol.md (the protocol), captures/ (recorded frames used as test vectors)
```

## Build and run

Install Rust from https://rustup.rs, then:

```
cargo build --release
cargo test --workspace
cargo run --release -p axon-gui            # the Simulator box is unticked at start: tick it to run without hardware
cargo run --release -p axon-cli -- info    # read only
```

Binaries end up in `target/release/`: `axon-programmer` (the app) and `axon-cli`.

Platform prerequisites:
- **Windows:** the MSVC C++ build tools (Visual Studio Build Tools, workload "Desktop development with C++").
- **Linux:** `pkg-config`, `libudev-dev libasound2-dev` and a C compiler (`sudo apt install build-essential pkg-config libudev-dev`),
  and a udev rule so the programmer is readable without root (below).
- **macOS:** the Xcode command line tools (`xcode-select --install`). macOS may ask for Input Monitoring permission.

Linux udev rule, saved as `/etc/udev/rules.d/99-axon.rules`, then replug the programmer:

```
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0473", ATTRS{idProduct}=="13aa", MODE="0666"
```

## Command line

```
axon-cli info  [--sim]                read identity and settings (read only)
axon-cli dump  [--sim]                print the raw 59-byte settings block as hex (read only)
axon-cli pulse <500..2500> --yes      MOVE the servo to that pulse width (us), clamped
axon-cli bootprobe [--sim]            ask the programmer for its bootloader id (writes nothing)
axon-cli flash <file.sfm> --yes       ERASE and flash the servo with a firmware file
```

`--sim` uses a simulated programmer and servo instead of USB.

## Firmware: Flash and Recover

- **Flash firmware...** opens a small window with the **built-in vendor firmware** for the connected servo (MAX MK2 or
  MINI MK2, each in Servo Mode and CR Mode; nothing is chosen until you pick one), or **Choose a file...** for any other
  `.sfm`. Either way it refuses firmware for a different model.
- **Recover servo...** is for a servo that no longer answers. The programmer puts the servo into its bootloader itself, so a
  servo with hung or damaged firmware can still be flashed if its bootloader is intact. It cannot read the servo's model, so
  its window lists all four built-in firmwares (or **Choose a file...**): pick the one that matches your servo.
- Both ask for confirmation, show progress, stop at the first reply that is not what the protocol promises, and pause
  the app's servo polling for the whole update.
- The protocol is documented in `docs/hid-protocol.md`, section 9. The tests rebuild every frame of a recorded session
  byte for byte and run a full flash against the simulated device.

## Safety rules baked in

- Write is read-modify-write: bytes we do not understand are sent back exactly as read.
- Only fields verified in `docs/hid-protocol.md` are editable.
- Every servo write erases and reprograms a flash page, so there is no auto-write.
- The hidden firmware command `0x5A` is intentionally not implemented.
- A firmware file may only touch flash addresses 0x0400..0x1DFF (the range all vendor firmwares use). The bootloader
  below 0x0400 is never erased: a file that asks for it is refused when it is opened and again by the flasher, before
  any frame is sent.
- The servo is polled at the stock program's pace (about once per 1.2 s). Faster polling is suspected of hanging a
  servo's firmware, which only a power cycle clears. Nothing is polled during a flash.

## Testing on macOS / Linux (checklist for Andrei)

Real USB has only been tried on Windows. The code itself is checked automatically on **Windows, Linux and macOS** by
GitHub Actions (`.github/workflows/ci.yml`): every push builds the whole workspace and runs all tests and a command line
smoke test against the simulated device. CI is green on all three systems, so steps 1 and 2 below should just work. What
CI cannot test is a real programmer on a USB port, which is what steps 3 to 5 are about. The list goes from harmless to
risky; stop and report at the first step that does not behave as described.

```
git clone https://github.com/stefanconea/better-axon-programmer.git
cd better-axon-programmer
```

1. **Build and unit tests (no hardware).** `cargo build --release` then `cargo test --workspace`. All tests should pass
   (CI runs exactly this on macOS, so a failure here means something differs on your machine: report the first error).
2. **UI with the simulator (no hardware).** `cargo run --release -p axon-gui`, tick "Simulator" (it is off when the app opens), click Connect.
   You should see a servo (MAXMK2), the settings, the travel gauge (drag the round handles) and a live needle.
   "Flash firmware..." and "Recover servo..." work against the simulated device with a built-in firmware or any valid `.sfm`.
3. **Programmer plugged in, read only (first hardware test).** `cargo run --release -p axon-cli -- info`. Expect
   `Connected: USB programmer (USBBootloaderV1.4)`, then the servo's firmware, model and settings. Variants:
   - `No programmer found (VID 0x0473, PID 0x13AA)`: the OS does not show the device to the app. macOS: allow the
     terminal under System Settings, Privacy & Security, Input Monitoring. Linux: the udev rule above.
   - `Programmer found, but no servo is attached to it`: plug a servo into the programmer, wait 2 s, retry.
   - A timeout or a reply that does not match: report it. The report framing (first byte = report ID `04`, 64 bytes)
     is the thing most likely to differ per OS.
4. **App with the real servo.** Leave Simulator unticked (the default), Connect, wait for "Servo plug-in!". The settings should match what the
   stock Windows program shows, and the needle should follow the programmer's joystick.
5. **Only after 1 to 4:** position control moves the servo, and Write / Flash change what is stored on it. Do those only
   on a servo you can afford to lose. Back up first (`axon-cli dump` prints the 59-byte settings block as hex). If a servo
   stops answering, use **Recover servo...** with the same firmware, or the stock program on Windows.

**What to report:** OS, version and CPU (Intel or Apple Silicon), `rustc --version`, the exact error text or the app's log
box, and for USB problems the output of `info`. A screenshot of the window helps for drawing problems.

## Settings library and Over Load protection

- **Over load protection** (levels 1 to 3, time and power limit) is editable in the app. Time is stored as seconds x 13,
  the power limit as percent x 255 / 100 (see `docs/hid-protocol.md`). The app clamps what it writes to 0.5..19.5 s and
  10..100 %; the stock window's own limits are not known.
- **Only the fields you change are written.** Converting a stored byte to a display value and back can change the byte
  even when you touched nothing (Over Load percent `0xCA` is 79.2 %, shown as 79 %). So each field is compared with what
  the servo held when it was read, and unchanged fields keep their exact bytes (`crates/axon-core/src/settings.rs`).
- **The settings library** keeps saved settings inside the program, so you never have to choose a place on disk.
  **File > Save settings to library...** asks only for a name (the model's name is suggested; an existing name is
  refused, never overwritten). **File > Settings library...** lists everything saved; select an entry for **Load**,
  **Rename...**, **Export...** (a copy as a `.axoncfg` file anywhere you like) and **Delete...** (asks first, cannot be
  undone), and **Import file...** adds a `.axoncfg` file to the library. Load puts the editable settings into the window
  and refuses settings for a different model. Nothing is sent to the servo until you click Write, and serial, date,
  every other byte and the manufacturer values are never taken from saved settings. Saving does not include manufacturer
  edits that are not written. Each entry is a small text file (`.axoncfg`: format, model, firmware and the 59-byte block
  as hex) in the `library` folder of the program's data folder (hover "Saved settings" in the library window for the path).
