```
From Team #14270

 ██████╗ ██╗   ██╗ █████╗ ███╗   ██╗████████╗██╗   ██╗███╗   ███╗
██╔═══██╗██║   ██║██╔══██╗████╗  ██║╚══██╔══╝██║   ██║████╗ ████║
██║   ██║██║   ██║███████║██╔██╗ ██║   ██║   ██║   ██║██╔████╔██║
██║▄▄ ██║██║   ██║██╔══██║██║╚██╗██║   ██║   ██║   ██║██║╚██╔╝██║
╚██████╔╝╚██████╔╝██║  ██║██║ ╚████║   ██║   ╚██████╔╝██║ ╚═╝ ██║
 ╚══▀▀═╝  ╚═════╝ ╚═╝  ╚═╝╚═╝  ╚═══╝   ╚═╝    ╚═════╝ ╚═╝     ╚═╝

 ██████╗  ██████╗ ██████╗  ██████╗ ████████╗██╗ ██████╗███████╗
██╔══██╗██╔═══██╗██╔══██╗██╔═══██╗╚══██╔══╝██║██╔════╝██╔════╝
██████╔╝██║   ██║██████╔╝██║   ██║   ██║   ██║██║     ███████╗
██╔══██╗██║   ██║██╔══██╗██║   ██║   ██║   ██║██║     ╚════██║
██║  ██║╚██████╔╝██████╔╝╚██████╔╝   ██║   ██║╚██████╗███████║
╚═╝  ╚═╝ ╚═════╝ ╚═════╝  ╚═════╝    ╚═╝   ╚═╝ ╚═════╝╚══════╝
```

# Better Axon Programmer

A programmer for Axon servos that runs on a Mac, a Linux laptop, a Windows machine or an Android phone.

If you've ever stood in the pit with an Axon MAX MK2 that needed its range changed and the only Windows laptop on the
team was across the building, this is for you. The stock Axon Software MK2 is a Windows-only .NET program. We wanted
something we could run from whatever was in our backpack, so we worked out the USB protocol and the firmware format and
wrote our own.

<p align="center">
  <img src="docs/img/main-dark.png" width="520" alt="The main window, connected to the built-in simulator">
</p>

(That's the simulator, so you can click around without a servo plugged in. The real thing looks the same.)

## What it does

**Settings.** Read everything off the servo and write back only what you changed:

- sensitivity, damping factor, PWM power, inversion, soft start
- the special signal modes (Futaba SR, Sanwa SR, Futaba UR) and what the servo does when it loses signal
- the startup beep
- the three over load protection levels (time and power limit)
- travel: left range, right range and center offset, with a gauge you can drag

Anything you touch gets a `*` next to it until you write it. Every write erases and reprograms a flash page inside the
servo, so nothing is written until you press Write.

**Live numbers.** Output voltage, current, power and the peaks, straight from the programmer, plus a position control
with presets (500 / 900 / 1500 / 2100 / 2500 us) and the Auto Level sweep for checking a mechanism. It says in red when
something is going to move the servo.

**Firmware.** The stock firmware for the MAX MK2 and MINI MK2 (Servo Mode and CR Mode) is built into the app, so
reflashing a servo that you messed up doesn't need a download. You can also pick any `.sfm` file. The app refuses
firmware for the wrong model. There's a Recover button for a servo that stopped answering: the programmer puts the servo
into its bootloader itself, so it works as long as the bootloader is alive.

<p align="center">
  <img src="docs/img/flash.png" width="420" alt="The flash firmware window with the built-in firmware list">
</p>

**Settings library.** Save the settings of a servo under a name, load them onto the next one, rename, export and import
`.axoncfg` files. Handy when you have six servos on a robot that should all behave the same.

**Custom startup jingle.** The beep a servo makes at power-up can be replaced with your own tune, written as an RTTTL
ringtone. There's a small editor for it and a switch to patch it into every Servo Mode firmware you flash. It was tested
on a real MAX MK2. The CR Mode images are not patched yet.

<p align="center">
  <img src="docs/img/jingle.png" width="420" alt="The startup jingle editor">
</p>

**Other things.** Light and dark theme. A command line tool (`axon-cli`) for scripting. A locked "Manufacturer" menu with
the values the stock program hides (MinPower, SysAmp); it takes three warnings to unlock because nobody, including us,
knows what those values really do. Older v1 servos and AGFRC servos work through their own programmer, but that part is
less tested than the MK2 side.

## Running it

Install Rust from https://rustup.rs and clone the repo:

```
git clone https://github.com/stefanconea/better-axon-programmer.git
cd better-axon-programmer
cargo run --release -p axon-gui
```

Tick "Use simulator" to try it without hardware, or plug in the programmer and press Connect.

- **Windows:** you need the MSVC build tools (Visual Studio Build Tools, "Desktop development with C++").
- **macOS:** `xcode-select --install`. macOS may ask for Input Monitoring permission the first time it talks to the programmer.
- **Linux:** `sudo apt install build-essential pkg-config libudev-dev libgtk-3-dev`, and add a udev rule so you don't need root,
  then replug the programmer:

  ```
  SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0473", ATTRS{idProduct}=="13aa", MODE="0666"
  ```

More detail, and a checklist for testing on a new machine, is in [docs/app.md](docs/app.md).

### Android

The phone version is the same program with the columns stacked into one scrolling list and bigger buttons. You need a
phone that supports USB host (OTG) and a cable that fits the programmer. Build the APK with:

```
android/build.sh
adb install -r android/build/axon-programmer.apk
```

GitHub Actions also builds it on every push, so you can grab the APK from the latest run if you don't want to set up the
Android tools. Details are in [docs/android.md](docs/android.md). Fair warning: the interface has been tested a lot on a
phone, but the USB side is new and has only been checked without a servo attached. Test it on a spare servo first.

### Command line

```
axon-cli info                          read the identity and settings (read only)
axon-cli dump                          raw settings block as hex (read only)
axon-cli pulse 1500 --yes              move the servo to a pulse width in us
axon-cli flash firmware.sfm --yes      erase and flash a firmware file
axon-cli jingle in.sfm out.sfm --rtttl "..."   write a copy of a firmware with your own startup tune
```

Add `--sim` to any of them to use the simulated servo.

## Please read before flashing

- Flashing erases the servo's firmware and settings. Don't unplug anything or let the computer sleep until it says Done.
  If it fails halfway, run Recover with the same firmware.
- The bootloader is never touched. The app only writes the application area, and it refuses a file that asks for anything
  else.
- We only poll the servo about as fast as the stock program does. Faster polling seems to be able to hang the servo's firmware.
- The Manufacturer values are untested. Changing them can permanently damage a servo.
- This isn't made by Axon, and we are not affiliated with them. It works on our servos. Use it on yours at your own risk.

## How it works, for the curious

We took the stock exe apart to find the USB frames and the firmware container, recorded real sessions, and wrote the
protocol down. Everything the app sends is covered by tests that replay those recordings byte for byte, plus a simulated
servo, so most of the code runs in CI without any hardware.

```
crates/axon-core   protocol, settings, firmware files, flasher, simulator (no I/O, all tested)
crates/axon-hid    USB link to the programmer (hidapi, or the Android USB API)
crates/axon-cli    the command line tool
crates/axon-gui    the app (egui), used by both the desktop program and the Android app
android/           Java activity, manifest and the build script for the APK
docs/              the protocol write-up, captures of real traffic, build notes
firmware/          the stock firmware files, decrypted and disassembled, plus our mods
tools/             scripts for decrypting and re-encrypting firmware, the icon generator
```

- [docs/hid-protocol.md](docs/hid-protocol.md): the USB protocol and the firmware update, frame by frame
- [firmware/spec/sfm_format.md](firmware/spec/sfm_format.md): the `.sfm` file format and its encryption
- [firmware/disasm/README.md](firmware/disasm/README.md): notes on the firmware disassembly
- [firmware/mods/startup_sound/README.md](firmware/mods/startup_sound/README.md): how the startup jingle patch works

We haven't been able to tell which microcontroller is inside the servos, so the register names in the disassembly are
guesses borrowed from a similar chip. Don't trust them.

## Who made this

Made by Andrei "PzmuV1517" Banu and Stefan Conea of QuantumRobotics #14270 <3

Licensed under MIT or Apache-2.0, at your option.
