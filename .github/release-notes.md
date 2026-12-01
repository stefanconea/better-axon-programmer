First proper release. This is what we use on our own servos, so it's tested on real hardware where we could and on a simulator everywhere else.

## Downloads

| Platform | File |
|---|---|
| Windows | `AxonProgrammer-1.0.0-windows-x64.zip` |
| macOS (Apple Silicon and Intel) | `AxonProgrammer-1.0.0-macOS.zip` |
| Linux (x86-64) | `AxonProgrammer-1.0.0-linux-x64.tar.gz` |
| Android 8+ | `AxonProgrammer-1.0.0-android.apk` |

Each desktop download has the app and the `axon-cli` command line tool.

## What's in it

- Read and write the settings of Axon MAX MK2 and MINI MK2 servos: sensitivity, damping, PWM power, inversion, soft start, special signal modes, signal loss, startup beep, over load protection, travel
- Live voltage, current and power, and a position control with presets
- Built-in stock firmware for Servo Mode and CR Mode, flashing from a file, and Recover for a servo that stopped answering
- Settings library: save, load, rename, export and import
- Custom startup jingle (RTTTL) with a Play button, patched into Servo Mode firmware when you flash
- Older v1 and AGFRC servos through their own programmer (less tested)
- Light and dark theme, and the same app on Android

## Before you use it

- Flashing erases the servo's firmware and settings. Don't unplug anything until it says Done.
- The Manufacturer values are untested and can damage a servo.
- The apps aren't code-signed. macOS will say it can't verify the developer: right-click the app and choose Open. Windows SmartScreen may ask you to confirm. The Android APK is signed with a debug key, so you have to allow installs from your browser or file manager.
- Android needs a phone with USB host (OTG) and a cable that fits the programmer. The interface is well tested on a phone, but the USB side hasn't been tried with a real programmer yet. Use a spare servo first.
- On Linux, copy `99-axon.rules` to `/etc/udev/rules.d/` and replug the programmer so you don't need root.

Not made by Axon and not affiliated with them. Use at your own risk.
