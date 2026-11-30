# Android app

The same program as the desktop one, as an Android app: the Rust core (`axon-core`) and the egui window (`axon-gui`) run
inside a `NativeActivity`; only three things are Android-specific and live outside the shared code.

| What | Where |
|---|---|
| USB link to the programmer | `crates/axon-hid/src/android.rs` (Rust end) and `android/java/.../AxonActivity.java` (Android USB host API) |
| File picking, saving, where files live | `crates/axon-gui/src/platform.rs` (Rust end) and `AxonActivity.java` (system document picker) |
| Phone layout and touch sizes | `crates/axon-gui/src/lib.rs` (`is_narrow`), `theme::touch_sizes` |

Everything else (settings, settings library, firmware flashing, built-in stock firmware, jingle editor, manufacturer settings)
is the same code as on the desktop. The simulator is desktop only.

## What is different on a phone

- **Layout.** Narrower than 700 points, the two columns become one scrolling column (Servo, Settings, Over load, then Travel,
  Position, Current). The menus, the toolbar and every window are the same. Touch targets and text are larger.
- **USB.** Android does not give apps raw HID devices, so the Java side opens the programmer through the USB host API and
  moves the 64-byte reports. The first time, Android asks to let the app use the programmer (tick "always"). The phone needs
  USB host (OTG) support and a cable or adapter that fits the programmer's USB port. Plugging the programmer in offers to open
  the app.
- **Typing.** egui cannot open Android's keyboard, so tapping a text box or a number (over load levels, ringtone, names,
  MinPower...) opens a small dialog with the keyboard; OK puts the answer back. Sliders can be dragged, and their value box is
  tappable. The window is drawn below the status bar and above the gesture bar.
- **Files.** *Choose a file...*, *Import* and *Export* use Android's document picker. A picked file is copied into the app's
  cache and read from there. The settings library and the jingle live in the app's private files folder.
- **Screen.** Keep the screen on while flashing; do not switch apps until it says Done.

## Icons

`tools/make_icon.py` draws the icon (the Travel gauge: green arc, ticks, needle, handles) and writes everything from it:
`assets/icon/` (1024 px picture, 256 px window icon, `icon.icns` for macOS, `icon.ico` for Windows) and the Android launcher
icons in `android/res` (an adaptive icon plus legacy sizes). The desktop program sets the window/taskbar icon from the 256 px
picture. For a macOS `.app`, copy `icon.icns` to `Contents/Resources/AppIcon.icns` and add `CFBundleIconFile` = `AppIcon`
to `Info.plist`. (Putting the `.ico` into a Windows `.exe` needs a resource step that is not set up.)

## Building

Needs the Android SDK with an NDK, a JDK 17, rustup with the Android targets and `cargo-ndk`:

```
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk
android/build.sh                       # -> android/build/axon-programmer.apk (64-bit ARM phones)
FEATURES=sim-ui android/build.sh       # a build with the simulator controls, for looking at the whole UI without a programmer
ABIS="arm64-v8a x86_64" android/build.sh   # also for the x86_64 emulator
adb install -r android/build/axon-programmer.apk
```

No Gradle: the script builds the library with `cargo ndk`, compiles the Java with `javac` and `d8`, and packs and signs
the APK with `aapt2`, `zipalign` and `apksigner` (a local debug key, `android/debug.keystore`, created on first use).
If `cargo` finds a Homebrew Rust instead of rustup's, the Android targets are "not installed": the script puts
`~/.cargo/bin` first for that reason.

## What has and has not been tested

- The shared code is unchanged and covered by the same tests (`cargo test --workspace`).
- The APK builds and runs on a real phone (Nothing A024, Android 17): the layout, touch, menus, the keyboard dialog and
  Connect (which correctly reports "No programmer found" with nothing plugged in) were checked. The Android app has **no simulator** (the
  "Use simulator" box and the Simulator menu are left out); it only talks to a real programmer.
- **A real programmer has not been connected to the phone yet.** It follows the same 64-byte report exchange as the desktop link; if the
  programmer's HID interface has no interrupt OUT endpoint the Java side falls back to a SET_REPORT control request.
  Treat the first real flash from a phone like any first flash: use a spare servo and keep the stock firmware ready.
