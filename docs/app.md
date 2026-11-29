# Axon Programmer (cross-platform app)

C# / .NET 8 / Avalonia 11. Meant to run on Windows, Linux and macOS (only Windows tested so far; see the checklist at the end).

```
src/Axon.Protocol   frames, config block decoding, IServoTransport, SimulatedServo (no hardware)
src/Axon.Hid        real USB transport (HidSharp), VID 0x0473 PID 0x13AA
src/Axon.App        Avalonia UI (MVVM)
src/Axon.Cli        read-only command line: `axon-cli info [--sim]`, `axon-cli dump [--sim]`
tests/              xUnit, checks decoding against a block captured from a real MAX MK2
```

## Build and run

```
dotnet build
dotnet test tests/Axon.Protocol.Tests
dotnet run --project src/Axon.App       # tick "Simulator" to run without hardware
dotnet run --project src/Axon.Cli -- info
```

Needs the .NET 8 SDK (not 10/11: Avalonia 12 needs a newer compiler than SDK 8, so this
project is on Avalonia 11.3). `nuget.config` at the repo root pins nuget.org as the only source.

## Firmware: Flash and Recover

- **Flash servo...** flashes a `.sfm` to the detected servo. It refuses a file for a different model.
- **Recover...** is for a servo that no longer answers. The programmer puts the servo into its bootloader
  itself, so a servo with hung or damaged firmware can still be flashed if its bootloader is intact.
- Both ask for confirmation, show progress, stop at the first reply that is not what the protocol promises,
  and pause the app's servo polling for the whole update.
- `axon-cli flash <file.sfm> --yes [--sim]` and `axon-cli bootprobe` do the same from the command line.
- The protocol is documented in `docs/hid-protocol.md`, section 9. Tests rebuild every frame of a recorded
  session byte for byte and run a full flash against a simulated bootloader.
- Verified on real hardware on Windows with a MAX MK2 (re-flashing the image it already ran).

## Safety rules baked in

- Write is read-modify-write: bytes we do not understand are sent back exactly as read.
- Only fields verified in `docs/hid-protocol.md` are editable.
- Every servo write erases and reprograms a flash page, so there is no auto-write.
- Hidden firmware command `0x5A` is intentionally not implemented.
- The servo is polled at the stock program's pace (about once per 1.2 s). Faster polling is suspected of hanging a servo's firmware.

## Testing on macOS / Linux (checklist for Andrei)

Only Windows has been tested so far. This list goes from harmless to risky; stop and report at the first step
that does not behave as described.

**Where the code is:** branch `avalonia-app` (it already contains the spec from `protocol-spec`). `main` only has the stock exe.

```
git clone https://github.com/stefanconea/better-axon-programmer.git
cd better-axon-programmer
git switch avalonia-app
```

Install the **.NET 8 SDK** (https://dotnet.microsoft.com/download/dotnet/8.0). Check with `dotnet --version` (8.0.x).
Use SDK 8, not 10 or 11: the project is pinned to Avalonia 11.

1. **Build and unit tests (no hardware).**
   `dotnet build` then `dotnet test tests/Axon.Protocol.Tests`. All tests should pass. They rebuild every frame of a
   recorded firmware update byte for byte and run a full flash against a simulated bootloader.
2. **UI with the simulator (no hardware).**
   `dotnet run --project src/Axon.App`, leave "Simulator" ticked, click Connect. You should see a servo (MAXMK2),
   sliders, the travel gauge (drag the round handles) and the live needle. "Flash servo..." and "Recover..." work
   against a simulated bootloader with any valid `.sfm` (a vendor `.sfm` is not in the repo).
3. **Programmer plugged in, read only (first hardware test).**
   `dotnet run --project src/Axon.Cli -- info`. It only reads. Expect `Connected: USB programmer (USBBootloaderV1.4)`,
   then the servo's firmware, model and settings. Variants:
   - `No programmer found (VID 0x0473, PID 0x13AA)`: the OS does not show the device to the app. **macOS:** allow
     the terminal / app under System Settings, Privacy & Security, Input Monitoring. **Linux:** needs a udev rule (below).
   - `Programmer found, but no servo is attached to it`: plug a servo into the programmer, wait 2 s, retry.
   - A timeout or a reply that does not match: report it (see "What to report"). The report framing is the thing most
     likely to differ per OS (first byte = report ID `04`, 64 bytes).
4. **App with the real servo.** Untick Simulator, Connect, wait for "Servo plug-in!". The settings should match what the
   stock Windows program shows, and the needle should follow the programmer's joystick.
5. **Only after 1 to 4:** position control moves the servo, and Write / Flash change what is stored on it. Do those
   only on a servo you can afford to lose. Back up first (`dotnet run --project src/Axon.Cli -- dump` saves the
   59-byte settings block as hex). If a servo stops answering, **Recover...** with the same `.sfm`, or use the stock
   program on Windows. Never run polling loops faster than the app does (about once per 1.2 s per servo): it is
   suspected of hanging a servo's firmware.

**What to report:** OS, version and CPU (Intel or Apple Silicon), `dotnet --version`, the exact error text or the app's
log box, and for USB problems the output of `info`. A screenshot of the window helps for drawing problems.

**Linux udev rule** (adjust the group to your system), save as `/etc/udev/rules.d/99-axon.rules`, then replug:

```
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0473", ATTRS{idProduct}=="13aa", MODE="0666"
```

**Known risks on other platforms (all untested):** HID report framing and report length (HidSharp normally includes
the report ID in the first byte, as on Windows), device permissions, and font fallback for the log box
(`Consolas,Menlo,monospace`).
