# Handoff notes for a new Claude Code session

Read this first, then `docs/hid-protocol.md` (full protocol spec) and `docs/app.md` (build/run/checklist) as needed.
This file is a snapshot of project state and working agreements, not a spec — if code and this file disagree, trust
the code and fix this file.

## What this project is

A pure-Rust, cross-platform replacement for the stock Windows-only "Axon Software MK2" (`Axon_Software_MK2_v1.1.2.exe`,
kept in the repo root for reference/testing) — the USB programmer tool for AGF "MAX MK2" servos. Cargo workspace in
`crates/`: `axon-core` (protocol, settings, telemetry, firmware update, simulated device), `axon-hid` (hidapi link),
`axon-cli`, `axon-gui` (egui). It also supports the older **v1 servos** and **AGFRC servos** through their own v1
programmer (see "v1 programmer: Axon v1 and AGFRC servos" below). Everything is on `main`. Two people work in this repo: the user (owner) and Andrei Banu
(firmware reverse engineering, `startup-jingle` work). Must stay portable — only Windows has real USB hardware tested
so far; GitHub Actions CI (`.github/workflows/ci.yml`) builds and runs the test suite (simulator only) on Windows,
Linux and macOS on every push.

## Hard safety rules (ask before doing any of these)

- **The user's priority is always: restore a broken servo first**, before any feature work, if one is ever dead/unresponsive.
- The user tests on **real hardware**: a MAX MK2 servo + USB programmer. Before sending anything that writes or moves
  the servo, ask first, and take a read-only backup of the config block (`dump`/`info` in axon-cli, or Read in the GUI)
  before any write test.
- **Never poll the servo identity (`0x8A`) faster than the stock program** (about once per 1.2 s with a servo present).
  Faster polling is suspected to hang the servo firmware (it has endless-loop error paths in some states). Never poll
  during a flash. Also: identity requests reach the servo over the signal wire and disturb its pulses (a CR-mode servo
  spun with the joystick slowed down now and then; the sweep stuttered), so the worker sends none while the laptop
  drives the signal or the output pulse is away from rest (outside 1500 +/- 40 us); see `identity_poll_blocked`.
- **Every `0xCB` write erases and reprograms a flash page** on the servo. Flash endurance is limited — never write on
  every UI tick, only on explicit user action, and only write fields the user actually changed (`EditableSettings::apply`
  diffs against a baseline so untouched fields keep their exact original bytes — this matters because re-deriving a
  display value and writing it back can change a byte even when nothing was touched, e.g. Over Load percent).
- **Firmware update needs the "pulse-off" frame (`04 AC 00 00...`) before `0x80`.** A servo that stops answering can
  usually be recovered by flashing through the programmer (GUI's "Recover servo..." button), because the programmer drives
  the servo into its bootloader regardless of firmware state.
- **Flash guard**: a firmware update may only touch flash `0x0400..0x1DFF` (`SfmFile::check_flash_range` in
  `crates/axon-core/src/update/mod.rs`) — never erase/write the bootloader region. Checked on load and again before
  any frame is sent.
- **Never send `0x5A`** (`cmd::RESTORE_DEFAULTS_UNKNOWN` in `frame.rs`) — it's the stock "Default" button's command,
  reads 44 bytes from code flash `0x1F90..0x1FBB` (outside the shipped firmware image) into the config area. If that
  flash region is erased on a given unit this would write `0xFF` garbage over the whole config. Documented, not
  implemented, on purpose.
- **The hidden MinPower (0x08) / SysAmp (0x01) bytes are only ever written from the GUI's Manufacturer section** —
  real settings, restricted by the manufacturer (the stock exe hides them behind a licence check), unknown
  ranges/electrical meaning, **never tried on hardware**. The user asked for them (the user reports the `license.dat`
  came from the manufacturer, AGF RC); the app does not read or check `license.dat`. Its only gate is three warnings
  (menu bar > Manufacturer; locked again at every start), and a Write that carries them asks once more and sends only
  the byte(s) changed. They live in `Manufacturer` in `main.rs`, apart from `EditableSettings`, so ordinary Write,
  loading settings from the library and saving to it never touch them (a core test proves an ordinary Write leaves them alone).
  Do not add any other path that changes them; ask first. See §5.1 of `docs/hid-protocol.md`. (There's a `license.dat` unlock the user and I worked out for *inspecting* the stock
  window — in the stock program we only ever look. The file is tied to the
  user's machine ID. It was originally kept out of git, but at the user's explicit request it was committed to `main`
  (`dcb58ff`), so it is in the history now; don't add other machine-specific or secret files the same way without
  asking.)
- **Never add a co-author or attribution line to commits or PR descriptions in this repo** (explicit user rule; it
  overrides any attribution reminder from the tooling). The user also set `attribution` to empty in their local,
  gitignored `.claude/settings.local.json`. Pushing to `main` was blocked earlier, but a plain `git push origin main`
  worked when the user asked for it in the sweep session; still only push when asked, and pull first.
- Windows quirks: the PC can lock itself during long automation; the stock exe sometimes freezes when Frida-hooked.
  Ask the user to unlock/keep the PC awake rather than assuming a hang is code-side.

## How the stock exe gets read

The stock exe is **heavily obfuscated** (Dotfuscator: control-flow flattening into `switch`/`goto` state machines,
single-Unicode-codepoint identifiers, encrypted string literals). Decompiled once with `ilspycmd` into a scratchpad
directory (not in the repo — it's a *session* scratchpad, regenerate if needed: `ilspycmd -p -o <outdir>
Axon_Software_MK2_v1.1.2.exe`, needs .NET SDK). Key facts for reading it again:

- The string decryptor is `internal static string b(string, int)`, defined inside the file matching codepoint
  **U+1700** (`<1700>.cs` after ilspy's filename mangling) — which is *also* a custom UserControl/slider class in the
  same file (Dotfuscator merged unrelated small types alphabetically). Algorithm: key `= 1443812416 + a_` where `a_`
  is a per-method local (`int a_ = N;` near the top of whichever method calls `global::<that class>.b(...)`); then for
  each UTF-16 char, swap two XOR'd bytes. A working Python port of this was used throughout the session — re-derive it
  from the decompiled `b()` method if the scratchpad is gone, it's about 20 lines.
- Control names/labels come from `.Name = S['...']` / `.Text = S['...']` assignments in `InitializeComponent` once
  strings are decrypted — that's how every control (`cbSoftStart`, `spinLeftRange`, `togLowReturn`, etc.) got mapped
  to its byte/bit in the config block.
- The main logic lives in a file the session called `c.cs` (the main form). Settings are collected into a `structure`
  of type `ᜁ` (59-ish byte struct matching `ConfigBlock`) right before a `0xCB` write; reading that collection routine
  field-by-field is how every byte/bit mapping in `docs/hid-protocol.md` was derived — never guessed, always read from
  code and then cross-checked against a real sweep (change one control, diff the written block).
- Shift+Read opens a hidden licence-gated dialog (class `a` in the decompiled source) — see the MinPower/SysAmp note
  above and §5.1 of the protocol doc for the full story (including that the "super" licence token is a dead end that
  just logs a word, "normal" is what actually opens it).

## Where things stand (feature parity with the stock app)

Implemented in `axon-gui`: Connect/Disconnect/Simulator, Read/Write, the settings library (save / load / rename / export / import / delete), Flash
firmware.../Recover servo..., position control (joystick takeover + the 5 stock presets 500/900/1500/2100/2500 us), live
telemetry (output pulse, control source, voltage, current, power, peaks + a flat 0-5 A current bar), travel gauge (left/right
range + centre, redrawn nicer than the stock one), Sensitivity, Damping, PWM power, Inversion, Soft Start (1–11,
decoded encoding: 1–10 stored as-is, 11 as `0xFF`), special signal type (Standard/FUTABA SR/SANWA SR/FUTABA UR — red
toggle buttons, not a dropdown, per explicit user request), on-signal-loss behaviour (Release/Keep Position/Go
Neutral), startup beep, Over Load protection (3 levels, percent + seconds).

Also implemented: the **Mode dropdown** (Manual / Auto Level 1-8), the programmer's automatic sweep, command `0xA9`
(read from the stock exe and captured on hardware; `docs/hid-protocol.md` command table).

**Not yet implemented, each independently addable:**
- **Test toggle** (`togLowReturn`, the "Signal Test" panel; command `0xAD`): **not the sweep** (that is `0xA9`, above).
  Frame `04 ad 0f 32 64 96 <upper> <centre> <lower>`; the stock program sends no cancel and watches status byte 24.
  Purpose unconfirmed, never sent; documented in the protocol doc.
- **Type dropdown** — the *programmer's own* output signal timing (table in §5.1), not a servo setting; changes what
  pulse range position control should use. Not wired up; app currently always behaves like "NORMAL" (500–2500 us).
- **Stepping +/− buttons** — client-side pulse nudge, cosmetic.
- **Pulse-source toggle (`0xAA`)** — trigger not fully confirmed in captures.
- **UPF button** — not traced yet, unknown what it sends.
- Intentionally not planned: `0x5A` default-reset, ProPTL slider (duplicate of Over Load L1
  time byte).

## v1 programmer: Axon v1 and AGFRC servos

A second USB programmer, **VID 0x0471** (PID 0x13AA, product `USBBootloader V1.3`), serves the older Axon v1 servos and
AGFRC servos. Same 64-byte report-4 frames as v2, different details; everything is in `crates/axon-core/src/v1.rs` and
the "v1 servos" / "AGFRC servos" sections of `docs/hid-protocol.md`. `HidLink` opens either programmer (v2 first if
both are plugged in) and reports `Generation::V1` / `V2`; the GUI switches to the v1 panel (`crates/axon-gui/src/v1_ui.rs`)
for a v1 programmer. The CLI refuses a v1 programmer.

- **Sources:** the stock v1 program (`Axon_Servo_Programming_Software_v1.0.5 (3).exe`) and the AGF programmer software
  (`agfproggramer.exe`), both in the repo root, untracked, both native **C++Builder** exes (not .NET: ilspycmd does not
  work). Read them like this: parse the form resource (`TPF0`, control names / captions / Min / Max), parse the
  published field table (`<u32 offset><u16 class><shortstring name>`) to get each control's offset in the form object,
  then find code that loads `[reg + offset]` and disassemble it (Python `capstone` + `pefile`, in a venv). Ghidra 12.2
  is installed at `C:\Users\Stefan\tools\ghidra` but was not needed. **Wire captures beat static reading**: a Frida
  hook on `WriteFile` / `ReadFile` (`capture_v1.py`-style, passive) settled the AGFRC write after the static reading had
  followed the wrong routine (the file save).
- **Rules learned on the real hardware:**
  - The v1 programmer finds a servo only when it is **plugged in after the software has connected** (identity answers
    `fa` until then).
  - It needs a **pause between a reply and the next request**: a request ~1 ms after a reply was refused (status 0x02)
    and from then on every settings request failed until the servo was re-plugged. `v1::REQUEST_GAP` = 50 ms (40 ms
    worked; the stock programs use 25..80 ms). A refused request (status 0x02) has the same after-effect.
  - Identity polls in the app: every 1.2 s (the stock v1 program polls every 0.31 s).
- **Which servo:** the identity reply's first byte: `0x03` = Axon v1 (95-byte block, read and written as 59 + 36 bytes),
  `0x33` = AGFRC (43-byte block read with `04 cd 00 00 2b`, **written as 24 bytes** `04 cb 00 00 18`; byte 0x19 counts
  writes). Other values: "not supported", nothing read or written.
- **What works (confirmed on the user's servos):** Axon v1 read / write of every stock-window setting except the signal
  range (removed on the user's request), Max power shown as a percentage; AGFRC read / write (Soft Start change written
  and read back). Writes re-encode only changed fields; every other byte goes back as read.
- **Probes:** `cargo run -p axon-hid --example v1probe` / `v2probe`: read-only, print raw replies. The v2 (MK2)
  programmer does not reach an AGFRC servo (identity stays "no servo").
- **Captures:** `docs/captures/v1-read-write.txt` (stock v1 program, Axon v1 servo), `docs/captures/agfrc-read-write.txt`
  (AGF program, AGFRC servo).
- **v1 firmware update:** `.sfw` files are read (`SfmFile::parse`, AES-128 key `T` x16, see `docs/hid-protocol.md` section 3.2d). The flasher
  is generation aware (`update/flasher.rs`): on a v1 programmer it skips the pulse-off frame, uses the v1 enter/finish frames and zero
  padding, as captured from the stock v1 software (`docs/captures/v1-firmware-update-hid.txt`). Tested against `SimulatedV1Device` only;
  **never run on a real v1 servo from our app yet** (the stock v1 software flashed the test servo several times with the same file for
  the captures). `axon-cli flash <file.sfw> --yes` and `axon-cli bootprobe` work with a v1 programmer and check the servo model (a Mini and
  a Max share bootloader id 0801); the app has no v1 flash button yet. Plug the v1 servo in after the software connects.
- **Not done:** v1 / AGFRC settings files (`.svo`), the AGF window's OCP / OTP fields (bytes 0x00 / 0x18 / 0x19 of the AGFRC block are
  never touched), other servo types behind the v1 programmer, a v1 flash button in the app.
- ESP32 signal-wire sniffer and drive-test sketches live in `tools/esp32-sniffer/` (what worked on a v2 servo: `docs/hid-protocol.md`
  section 3.2e).

## Code map (axon-core)

- `v1.rs` — the v1 programmer: frames, `V1Client` (keeps `REQUEST_GAP`), Axon v1 `V1Block` / `V1Settings`, AGFRC
  `AgfBlock` / `AgfSettings` (v2 encoders + raw Sensitivity), `SimulatedV1Device` (Axon v1 or, with `agfrc()`, AGFRC;
  refuses too-fast requests and too-long AGFRC writes like the real hardware). Tests: `tests/v1.rs`.
- `frame.rs` — frame build/parse, `cmd` module with all known command bytes + doc comments on what's confirmed vs
  guessed.
- `pulse.rs` — position-control constants/frames (`PRESETS`, `setup_frame`, `pulse_off_frame`).
- `link.rs` — `ProgrammerLink` trait (`exchange`, real HID impl in `axon-hid`, simulated impl in `sim.rs`) and
  `Client<L>` (the actual protocol: `handshake`, `read_identity`, `read_block`, `write_block`, `read_telemetry`,
  `take_control`, `set_pulse`). **This is the right place to add a new `Client` method for the sweep test.**
  `as_simulated()` lets the GUI reach into `SimulatedDevice` for the "unplug servo" / "press joystick" test controls.
- `config.rs` — `ConfigBlock` (59-byte settings block), byte/bit accessors (`damping`, `sensitivity`,
  `pwm_power_percent`, `soft_start_level/set_soft_start_level`, `signal_type/set_signal_type`,
  `lose_signal/set_lose_signal`, `startup_beep/set_startup_beep`, `left_range`/`right_range`, signed `neutral`,
  `over_load_percent/seconds`), `Sensitivity`/`SignalType`/`LoseSignal` enums.
- `settings.rs` — `EditableSettings` (plain-number mirror of the block for the UI) + `apply(&self, block, baseline)`:
  **only writes fields that differ from baseline**, this is the "don't rewrite untouched bytes" rule in code.
- `settings_file.rs` — `.axoncfg` text format (one settings entry / exported file).
- `settings_library.rs` — the program's own library of saved settings: one `.axoncfg` per entry in a folder it manages
  (`eframe::storage_dir(...)/library`); validated names (nothing can point outside the folder), atomic writes, never
  overwrites; save / load / rename / delete / export / import. GUI tests pass a temporary folder via `App::with_library`.
- `telemetry.rs` — `Telemetry` struct (output pulse, control source, voltage, current, power_good), formulas decoded
  from the stock exe's own poll handler, `PeakTracker`.
- `sim.rs` — `SimulatedDevice` (implements `ProgrammerLink`), `REAL_MAXMK2_HEX` (a captured real block used across
  tests), bootloader simulation (requires pulse-off first, matching real firmware behaviour).
- `update/stock.rs` — the four vendor images (MAX/MINI x Servo/CR) built into the program from `firmware/original/`
  (a test pins their SHA-256; `build_tag` reads the vendor's version tag at 0x1AF0). The GUI's Flash firmware... /
  Recover servo... picker offers them (flash: only the connected servo's model; recover: all four) before the usual
  confirmation.
- `update/{sfm.rs, frames.rs, flasher.rs, mod.rs}` — `.sfm` firmware file parsing (AES-128-CBC), flash guard
  constants (`APP_FLASH_START`/`APP_FLASH_END`/`PAGE_SIZE`), `Flasher` (guard check → pulse-off → enter bootloader →
  challenge/key → erase → write records with retries → finish).
- `tests/{config,protocol,settings,update}.rs` — capture-verified tests (byte-for-byte frame reproduction against
  `docs/captures/firmware-update-servo-mode.txt`), guard tests, settings round-trip tests. Run `cargo test --workspace`
  (note: PowerShell on this machine may not have `cargo` on PATH by default — `$env:Path += ";$env:USERPROFILE\.cargo\bin"`
  first, or just use the Bash tool where it's already on PATH).

## axon-gui structure

- `main.rs` — the `App` struct and the egui layout: menu bar, toolbar, left column (Servo, Settings, Over load
  protection), right column (Travel, Position control, Current indication), log, status bar. `Dirty` marks, per field,
  what differs from the servo's last-read values (the `*` next to a label and the count on the Write button); Write is
  disabled when nothing changed. `Cmd` enum (sent to the worker thread) and results channel.
- `theme.rs` — the look: flat, square-cornered classic-tool style in a light and a dark variant (menu bar > UI > System /
  Light / Dark; eframe's `persistence` feature remembers the choice and egui's memory such as the log height; the
  window position/size is deliberately not restored), no animation, always-visible scroll bars, the Quantum Robotics
  logo (`assets/quantum-robotics-logo.png`, scaled from the website's `logoFull.png`; small, at the right end of the menu
  bar, on a brand-blue plate `#1D4294` in the light theme because the artwork washes out on grey), and
  `group_box` (a titled border like classic dialogs). No small grey hint text in the UI: pass `Some(text)` to `group_box`
  for a "?" on the border with a tooltip. The log panel has a hard minimum height (`LOG_MIN_HEIGHT`). Colour only means something: orange `*` = changed and not written, red = special or
  dangerous state (keep using `red_toggle`/`DANGER` for those).
- GUI tests (`cargo test -p axon-gui`, `egui_kittest`, no display needed) drive the real window against the simulated
  device: every `?` shows its text, the UI menu switches theme, the toolbar stays on one row, and a contrast test keeps
  all text readable in both themes. Keep them passing when changing the layout or colours.
- `worker.rs` — background thread owning the `Client<L>`; polls telemetry every 120 ms and identity every 1.2 s
  (250 ms if no servo present yet) — **this cadence is the hard safety rule above, don't make it faster**; pauses
  polling during a flash.
- `gauge.rs` — the custom travel/position gauge widget (drag handles; the L/Center/R values are typed or stepped in
  fields under it), "the original gauge but better" per an early user request, and `current_bar` (flat 0-5 A bar).

## Firmware work (reverse engineering)

- `firmware/disasm/README.md` (the chip is **not identified**; register names are labels), `firmware/mods/startup_sound/`
  (a custom startup melody, confirmed on a real MAX MK2: reuses the stock beep's own code and register writes, which is
  why it is safe to try), `tools/emu8051.py` (an 8051 emulator that runs the real firmware bytes to measure behaviour),
  `tools/startup_sound.py` and `tools/verify_startup_sound.py`.
- Rule of thumb that has worked: a firmware change may **reuse what the stock firmware already does** (same registers,
  same values, same patterns) and change only counts and timing, and must be checked in the emulator against the stock
  behaviour first. Anything that drives the motor in a way the stock firmware never does needs the chip identified first.
- Flashing a servo is always an explicit decision of the user (see the hard rules above).

## Session conventions worth keeping

- When something is decoded from the stock exe's code (not guessed, not just "looks right from a sweep"), say so
  explicitly in docs and comments — distinguish "read from code" vs "observed in a sweep" vs "captured on the wire,
  trigger unconfirmed." The protocol doc's command table already marks each row this way.
- Prefer reading the stock exe's own logic over guessing when a setting's meaning is unclear — it has repeatedly
  turned out that a control assumed absent from the block (Type, Mode, Slow Return, Stepping, ProPTL) was actually
  controlling something else entirely (programmer-side timing, not a servo byte) rather than genuinely missing.
- The user prefers the "special" / non-default flag values (signal type, startup beep) to render as **red toggle
  buttons**, not neutral dropdowns — a deliberate UI choice already applied to Special Signal and Startup Beep;
  apply the same treatment to any future "usually off, dangerous/unusual when on" setting.
- `git` is reachable from the Bash tool on this machine; it is **not** on PATH in the default PowerShell session here
  (add `$env:Path += ";$env:USERPROFILE\.cargo\bin"` for `cargo`, use Bash directly for `git`).
