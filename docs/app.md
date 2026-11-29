# Axon Programmer (cross-platform app)

C# / .NET 8 / Avalonia 11. Runs on Windows, Linux and macOS (only Windows tested so far).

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

## Safety rules baked in

- Write is read-modify-write: bytes we do not understand are sent back exactly as read.
- Only fields verified in `docs/hid-protocol.md` are editable.
- Every servo write erases and reprograms a flash page, so there is no auto-write.
- Hidden firmware command `0x5A` is intentionally not implemented.

## Platform notes (untested)

- Linux: needs a udev rule granting access to the hidraw device for `0473:13aa`.
- macOS: first run may prompt for Input Monitoring permission.
