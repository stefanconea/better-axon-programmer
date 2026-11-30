mod gauge;
mod jingle_ui;
mod platform;
mod theme;
mod touch;
mod v1_ui;
mod worker;

use std::time::Instant;

use axon_core::pulse;
use axon_core::settings::NEUTRAL_LIMIT;
use axon_core::settings_file::{self, SettingsFile};
use axon_core::settings_library::{Entry as LibraryEntry, Library};
use axon_core::telemetry::PeakTracker;
use axon_core::update::jingle::{self, Prefs as JinglePrefs};
use axon_core::update::{build_tag, SfmFile, STOCK_FIRMWARE};
use axon_core::{ConfigBlock, ControlSource, EditableSettings, Generation, LoseSignal, Sensitivity, SignalType, Telemetry};
use eframe::egui::{self, Align2, Button, RichText};
use gauge::{current_bar, range_gauge, GaugeState};
use theme::{changed_color, danger_text, group_box, DANGER};
use worker::{Cmd, Event, WorkerHandle};

/// Height of the log box at the top of the left column (about seven lines; it scrolls).
const LOG_HEIGHT: f32 = 110.0;

const HELP_SETTINGS: &str = "A * marks a setting you changed that is not written yet. Write to servo sends only the settings marked *; every other byte on the servo stays exactly as it was read.";
const HELP_OVERLOAD: &str = "Drag a number to change it, or double-click it to type one.";
const HELP_TRAVEL: &str = "Drag the round handles, or type the values. The needle shows the pulse the programmer is driving now. The scale is a visual aid only.";
/// Used for success messages; readable on both the light and the dark theme.
const SUCCESS_GREEN: egui::Color32 = egui::Color32::from_rgb(34, 160, 70);

const HELP_POSITION: &str = "Take control hands the servo to this program; press the joystick on the programmer to take control back. Pulse and Presets set the pulse the programmer sends. Auto Level 1 to 8 makes the programmer sweep the servo by itself.";
const HELP_MANUFACTURER: &str = "Restricted by the manufacturer. MinPower and SysAmp are raw values from 0 to 255; what they mean is not known. A * marks a value you changed. Write to servo asks one more time before it sends them. They are locked again every time the program starts.";

const WARNING_1: &str = "These settings (MinPower and SysAmp) are restricted by the manufacturer.\n\nThey are untested in this program. We do not know what they do, and changing them could permanently damage (\"fry\") your servo. Damage cannot be undone.\n\nContinue only if you have the manufacturer's guidance for the exact values you intend to use.";
const WARNING_2: &str = "Still here? Bold.\n\nYour servo has one job and, right now, it is doing it perfectly. These two numbers are the kind that make small electrons nervous. The manufacturer locked them away, and we still have no idea why.\n\nThere is no undo button for smoke.";
const WARNING_3: &str = "FINAL WARNING. Your servo has been informed of your decision. Its motor has written a will, and its capacitors are holding hands.\n\nInside every electronic part lives the magic smoke. It is what makes the part work, and once it escapes it cannot be put back in.\n\nIf you press the button below, you alone are responsible for whatever happens next. We will light a small candle in the log.";

const HELP_CURRENT: &str = "The bar shows the current from 0 to 5 A, orange above 4 A. Peaks are the highest readings since this servo was connected, or since you clicked Reset peaks.";

/// The settings the manufacturer restricts: MinPower (0x08) and SysAmp (0x01), raw bytes of unknown meaning. They are kept
/// apart from `EditableSettings` on purpose, so nothing that handles ordinary settings (Write, opening a settings file)
/// can change them. Locked at every start; only three warnings unlock them.
#[derive(Default)]
struct Manufacturer {
    /// Which of the three warnings is on screen (1..=3).
    warning: Option<u8>,
    unlocked: bool,
    min_power: u8,
    sys_amp: u8,
    /// What the servo held when it was read.
    base: Option<(u8, u8)>,
}

impl Manufacturer {
    /// `(MinPower changed, SysAmp changed)`. Nothing counts as changed while locked.
    fn changed(&self) -> (bool, bool) {
        match (self.unlocked, self.base) {
            (true, Some((min_power, sys_amp))) => (self.min_power != min_power, self.sys_amp != sys_amp),
            _ => (false, false),
        }
    }
    fn count(&self) -> usize {
        let (a, b) = self.changed();
        a as usize + b as usize
    }
    fn load(&mut self, block: &ConfigBlock) {
        self.min_power = block.min_power();
        self.sys_amp = block.sys_amp();
        self.base = Some((self.min_power, self.sys_amp));
    }
    fn clear(&mut self) {
        *self = Manufacturer { warning: self.warning, unlocked: self.unlocked, ..Manufacturer::default() };
    }
    fn revert(&mut self) {
        if let Some((min_power, sys_amp)) = self.base {
            self.min_power = min_power;
            self.sys_amp = sys_amp;
        }
    }
    /// Locking discards manufacturer edits that were not written, so none stays pending out of sight.
    fn lock(&mut self) {
        self.unlocked = false;
        self.revert();
    }
}

/// The extra question before a Write that carries manufacturer values.
struct MfgWrite {
    block: ConfigBlock,
    message: String,
}

/// What the library window is doing besides listing the entries.
enum LibraryAction {
    None,
    /// Typing a new name for the selected entry.
    Rename(String),
    ConfirmDelete,
}

/// The settings library window: the saved entries, which one is selected, and what is going on.
struct LibraryWindow {
    entries: Vec<LibraryEntry>,
    selected: Option<usize>,
    action: LibraryAction,
    /// The last result (or error), shown under the list.
    notice: String,
}

/// The small window that asks for a name when saving the current settings to the library.
struct SaveToLibrary {
    name: String,
    error: String,
}

/// The library folder inside the program's own data folder (None only if the system has no such folder).
fn default_library() -> Option<Library> {
    platform::data_dir().map(|dir| Library::new(dir.join("library")))
}

/// The "which firmware?" window shown by Flash firmware... and Recover servo...
struct Picker {
    recover: bool,
    /// Index into `STOCK_FIRMWARE`.
    selected: Option<usize>,
}

struct Confirm {
    title: String,
    message: String,
    button: String,
    image: Box<SfmFile>,
    recover: bool,
}

/// A toggle button that is filled red while enabled (used for the special, non-default flags).
fn red_toggle(ui: &mut egui::Ui, on: bool, text: &str) -> egui::Response {
    let mut label = egui::RichText::new(text);
    let mut button = egui::Button::new(label.clone());
    if on {
        label = label.color(egui::Color32::WHITE).strong();
        button = egui::Button::new(label).fill(DANGER);
    }
    ui.add(button)
}

fn blank_settings() -> EditableSettings {
    EditableSettings {
        sensitivity: Some(Sensitivity::UltraHigh),
        damping: 0.0,
        pwm_power: 0.0,
        inversion: false,
        soft_start: Some(11),
        signal_type: Some(SignalType::Standard),
        lose_signal: Some(LoseSignal::Release),
        startup_beep: false,
        left_range: 250.0,
        right_range: 250.0,
        neutral: 0.0,
        over_load_seconds: [10.5; 3],
        over_load_percent: [30.0; 3],
    }
}

struct App {
    worker: WorkerHandle,
    started: Instant,

    // connection
    simulator: bool,
    /// With the simulator: simulate a v1 programmer and servo instead of a v2 one.
    sim_v1: bool,
    /// Which servo generation the connected programmer serves (v2 until a programmer says otherwise).
    generation: Generation,
    v1: v1_ui::V1State,
    sim_servo: bool,
    connected: bool,
    servo_present: bool,
    status: String,
    /// The status text that reports a success (shown in green while it is still the current status).
    status_ok: String,
    log: Vec<String>,

    // what the servo reports
    model: String,
    firmware: String,
    serial: String,
    manufactured: String,
    /// The settings block as last read from the servo.
    block: Option<ConfigBlock>,

    // editable settings (only fields verified in docs/hid-protocol.md). `base` is what the servo held when it was read:
    // only fields that differ from it are written, so untouched fields keep their exact bytes.
    s: EditableSettings,
    base: Option<EditableSettings>,
    gauge: GaugeState,

    // position control (moves the servo; off until the user ticks the box)
    position_enabled: bool,
    /// Mode dropdown: 0 = Manual, 1..=8 = Auto Level (automatic sweep).
    mode: u8,
    pulse: f32,
    live_pulse: f32,
    control_text: String,
    last_source: ControlSource,
    /// The programmer's joystick set a new zero: the servo is re-read (its neutral changed) and the new centre shown.
    zero_refresh: Option<ZeroRefresh>,

    // current indication (voltage, current, power: read from the programmer's telemetry)
    tele: Option<Telemetry>,
    peaks: PeakTracker,

    // firmware
    flashing: bool,
    flash_fraction: f32,
    flash_phase: String,
    confirm: Option<Confirm>,
    picker: Option<Picker>,
    mfg: Manufacturer,
    mfg_write: Option<MfgWrite>,
    library: Option<Library>,
    library_window: Option<LibraryWindow>,
    /// The custom startup jingle: what is saved, where it is saved, and the editor window while it is open.
    jingle: JinglePrefs,
    jingle_path: Option<std::path::PathBuf>,
    jingle_editor: Option<jingle_ui::Editor>,
    /// True while the window is phone-sized (set every frame): the log goes to the end of the column.
    stacked: bool,
    save_to_library: Option<SaveToLibrary>,
    /// The vendor's version tag of each built-in firmware (same order as `STOCK_FIRMWARE`).
    stock_tags: Vec<Option<String>>,

    /// Quantum Robotics logo for the end of the menu bar (None if it could not be decoded).
    logo: Option<egui::TextureHandle>,
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let mut app = Self::with_library(ctx, default_library());
        app.jingle_path = platform::data_dir().map(|dir| dir.join("jingle.txt"));
        if let Some(text) = app.jingle_path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) {
            app.jingle = JinglePrefs::from_text(&text);
        }
        app
    }

    fn save_jingle_prefs(&mut self) {
        let Some(path) = self.jingle_path.clone() else { return };
        let result = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&path, self.jingle.to_text()));
        if let Err(e) = result {
            self.status = format!("The jingle could not be saved: {e}");
            self.log(self.status.clone());
        }
    }

    /// `library` is where saved settings live; tests pass a temporary folder so they never touch the real one.
    fn with_library(ctx: &egui::Context, library: Option<Library>) -> Self {
        Self {
            worker: worker::spawn(ctx.clone()),
            started: Instant::now(),
            simulator: false,
            sim_v1: false,
            generation: Generation::V2,
            v1: v1_ui::V1State::default(),
            sim_servo: true,
            connected: false,
            servo_present: false,
            status: if cfg!(target_os = "android") { "Not connected. Plug in the programmer, then tap Connect." } else { "Not connected. Plug in the programmer, or tick Simulator." }.into(),
            status_ok: String::new(),
            log: Vec::new(),
            model: "-".into(),
            firmware: "-".into(),
            serial: "-".into(),
            manufactured: "-".into(),
            block: None,
            s: blank_settings(),
            base: None,
            gauge: GaugeState::default(),
            position_enabled: false,
            mode: 0,
            pulse: pulse::NEUTRAL_US as f32,
            live_pulse: pulse::NEUTRAL_US as f32,
            control_text: "-".into(),
            last_source: ControlSource::Unknown,
            zero_refresh: None,
            tele: None,
            peaks: PeakTracker::default(),
            flashing: false,
            flash_fraction: 0.0,
            flash_phase: String::new(),
            confirm: None,
            picker: None,
            mfg: Manufacturer::default(),
            mfg_write: None,
            library,
            library_window: None,
            jingle: JinglePrefs::default(),
            jingle_path: None,
            jingle_editor: None,
            stacked: false,
            save_to_library: None,
            stock_tags: STOCK_FIRMWARE.iter().map(|f| f.load().ok().and_then(|image| build_tag(&image))).collect(),
            logo: theme::load_logo(ctx),
        }
    }

    fn send(&self, c: Cmd) {
        let _ = self.worker.tx.send(c);
    }

    fn log(&mut self, s: impl Into<String>) {
        let t = self.started.elapsed().as_secs();
        self.log.push(format!("[{:02}:{:02}] {}", t / 60, t % 60, s.into()));
        if self.log.len() > 500 {
            self.log.remove(0);
        }
    }

    fn clear_servo_state(&mut self) {
        self.block = None;
        self.v1.clear();
        self.base = None;
        self.mfg.clear();
        self.servo_present = false;
        self.position_enabled = false;
        self.mode = 0;
        self.model = "-".into();
        self.firmware = "-".into();
        self.serial = "-".into();
        self.manufactured = "-".into();
    }

    fn handle_events(&mut self) {
        while let Ok(ev) = self.worker.rx.try_recv() {
            match ev {
                Event::Log(s) => self.log(s),
                Event::Status(s) => self.status = s,
                Event::Connected(desc) => {
                    self.connected = true;
                    self.status = format!("{desc} connected. Waiting for a servo...");
                }
                Event::ConnectFailed(e) => {
                    self.status = e.clone();
                    self.log(format!("Connect failed: {e}"));
                }
                Event::Disconnected(m) => {
                    self.connected = false;
                    self.clear_servo_state();
                    self.status = m.clone();
                    self.log(m);
                }
                Event::ServoPresent(on) => {
                    self.servo_present = on;
                    if on {
                        self.peaks.reset(); // a new servo: start the peak readings again
                    }
                    if !on {
                        self.clear_servo_state();
                        self.status = "Servo unplugged. Waiting for a servo...".into();
                    }
                }
                Event::Generation(g) => self.generation = g,
                Event::AgfSettings { identity, block } => {
                    let name = block.name();
                    self.model = if name.is_empty() { "AGFRC servo".into() } else { name };
                    self.firmware = identity.version();
                    self.v1.load_agf(identity, *block);
                    self.servo_present = true;
                }
                Event::V1Settings { identity, block } => {
                    let name = block.name();
                    let cr = if identity.kind() == axon_core::v1::V1Kind::AxonCr { " (CR Mode)" } else { "" };
                    self.model = if name.is_empty() { format!("v1 servo{cr}") } else { format!("{name}{cr}") };
                    self.firmware = identity.firmware();
                    self.v1.load(identity, *block);
                    self.servo_present = true;
                }
                Event::Settings { block, .. } if self.zero_refresh.is_some() => self.merge_zero_refresh(*block),
                Event::Settings { identity, block } => {
                    self.firmware = identity.firmware();
                    self.model = block.model();
                    self.serial = block.serial();
                    self.manufactured = block
                        .manufacture_date()
                        .map(|(y, m, d)| format!("{y}-{m:02}-{d:02}"))
                        .unwrap_or_else(|| "?".into());
                    let s = EditableSettings::from_block(&block);
                    self.mfg.load(&block);
                    self.s = s.clone();
                    self.base = Some(s);
                    self.block = Some(*block);
                    self.servo_present = true;
                }
                Event::Telemetry(t) => {
                    self.peaks.update(&t);
                    self.tele = Some(t);
                    self.live_pulse = t.output_pulse_us.clamp(pulse::MIN_US, pulse::MAX_US) as f32;
                    self.control_text = match t.source {
                        ControlSource::Laptop => "Laptop (software)",
                        ControlSource::Joystick => "Joystick (programmer)",
                        ControlSource::ZeroSet => "Joystick (zero set)",
                        ControlSource::Unknown => "Unknown",
                    }
                    .into();
                    // The user pressed the joystick on the programmer to take control back: show it.
                    if self.position_enabled && t.source == ControlSource::Joystick && self.last_source == ControlSource::Laptop {
                        self.position_enabled = false;
                        self.log("Programmer joystick took control back.");
                        self.status = "Joystick has control. Tick the box to take it back.".into();
                    }
                    // The user pressed the joystick and the programmer handed control to the laptop by itself (this
                    // app sent nothing): unlock position control. Nothing is sent; the slider starts where the output
                    // is, so the next move does not jump.
                    if !self.position_enabled && self.servo_present && t.source == ControlSource::Laptop && self.last_source == ControlSource::Joystick {
                        self.position_enabled = true;
                        self.pulse = self.live_pulse;
                        self.log("Programmer joystick handed control to the laptop.");
                        self.status = "Laptop has control (handed over with the programmer's joystick).".into();
                    }
                    // The joystick's zero mode stored a new zero in the servo (its neutral changed): read it again.
                    if t.source == ControlSource::ZeroSet && self.last_source != ControlSource::ZeroSet && self.servo_present && self.zero_refresh.is_none() {
                        self.zero_refresh = Some(ZeroRefresh { due: Some(Instant::now() + std::time::Duration::from_millis(400)), retries: 2 });
                        self.log("Programmer joystick set a new zero: reading the servo.");
                    }
                    self.last_source = t.source;
                }
                Event::BootloaderChecked { image, source, result } => match result {
                    Ok(info) if info.id.eq_ignore_ascii_case(&image.bootloader_id) => {
                        self.status = format!("Bootloader responded ({} / {}).", info.version, info.id);
                        self.status_ok = self.status.clone();
                        let note = format!("Bootloader check passed: {} / {}.", info.version, info.id);
                        self.build_confirm(*image, source, true, note);
                    }
                    Ok(info) => {
                        self.status = format!(
                            "The bootloader responded ({} / {}) but this firmware is for bootloader {}. Nothing was changed.",
                            info.version, info.id, image.bootloader_id
                        );
                        self.log(self.status.clone());
                    }
                    Err(e) => {
                        // No answer: still offer to try. The update stops before erasing anything if the bootloader
                        // really does not answer, so trying is harmless; a wrong id is different and stays refused.
                        self.status = format!("{e}. Nothing was changed yet. You can still try anyway.");
                        self.log(self.status.clone());
                        let note = format!(
                            "Bootloader check failed: {e}.
You can still try: the update stops before erasing anything if the bootloader does not answer. Check the cable and that the servo is powered first."
                        );
                        self.build_confirm(*image, source, true, note);
                        if let Some(c) = self.confirm.as_mut() {
                            c.button = "Try anyway".into();
                        }
                    }
                },
                Event::FlashProgress(p) => {
                    self.flash_fraction = p.fraction();
                    self.status = format!("Updating: {} ({}/{})", p.phase, p.done, p.total);
                    self.flash_phase = p.phase;
                }
                Event::FlashFinished(res) => {
                    self.flashing = false;
                    match res {
                        Ok(()) => {
                            self.flash_phase = "Done".into();
                            self.status = "Done. Waiting for the servo to restart...".into();
                            self.clear_servo_state();
                        }
                        Err(e) => {
                            self.flash_phase = "Failed".into();
                            self.status = if e.servo_may_be_unbootable {
                                format!("Update failed: {e} The servo may not start until it is flashed again: use Recover with the same file.")
                            } else {
                                format!("Update failed: {e}")
                            };
                        }
                    }
                }
            }
        }
    }

    /// Anything edited since the servo was read.
    /// The servo was re-read after the joystick set a new zero. Only the centre is taken over into the window: the
    /// joystick wins over an unwritten edit of the centre, every other unwritten edit stays. The block and the baseline
    /// become what the servo holds now, so a later Write still changes only what the user edited.
    fn merge_zero_refresh(&mut self, block: ConfigBlock) {
        let old = self.base.as_ref().map(|b| b.neutral);
        let new = EditableSettings::from_block(&block);
        let changed = old != Some(new.neutral);
        if changed {
            self.s.neutral = new.neutral;
        }
        self.base = Some(new.clone());
        self.block = Some(block);
        self.servo_present = true;
        let z = self.zero_refresh.as_mut().expect("refresh pending");
        if changed {
            self.zero_refresh = None;
            self.log(format!("Zero changed with the programmer's joystick: center offset is now {:+.0}.", new.neutral));
            self.status = format!("Center offset is now {:+.0} (set with the programmer's joystick).", new.neutral);
        } else if z.retries > 0 {
            z.retries -= 1;
            z.due = Some(Instant::now() + std::time::Duration::from_millis(800));
        } else {
            self.zero_refresh = None;
            self.log("The programmer's joystick set a zero, but the center offset reads the same as before.");
        }
    }

    /// A v1 programmer is connected: the window shows the v1 panel and v2-only actions are off.
    fn is_v1(&self) -> bool {
        self.connected && self.generation == Generation::V1
    }

    /// Flashing needs a servo whose model is known: a v2 servo, or an Axon v1 servo (not an AGFRC one, which has no firmware file).
    fn can_flash_here(&self) -> bool {
        !self.is_v1() || self.v1.block.is_some()
    }

    /// The model name of the connected servo (what a firmware file's first line must name), empty when unknown.
    fn servo_model(&self) -> String {
        if self.is_v1() {
            self.v1.block.as_ref().map(|b| b.model()).unwrap_or_default()
        } else {
            self.block.as_ref().map(|b| b.model()).unwrap_or_default()
        }
    }

    fn has_changes(&self) -> bool {
        if self.is_v1() {
            return self.v1.changes() > 0;
        }
        self.base.as_ref().is_some_and(|b| *b != self.s) || self.mfg.count() > 0
    }

    /// The servo's block with the user's edits applied: exactly what Write would send. Unedited fields keep their bytes.
    fn edited_block(&self) -> Option<ConfigBlock> {
        let (orig, base) = (self.block.as_ref()?, self.base.as_ref()?);
        let mut b = orig.clone();
        self.s.apply(&mut b, base);
        Some(b)
    }

    /// What Write sends: the ordinary edits, plus MinPower / SysAmp only if they are unlocked and changed. (Saving a
    /// settings file uses `edited_block`, which never carries them.)
    fn block_to_write(&self) -> Option<ConfigBlock> {
        let mut b = self.edited_block()?;
        if let (true, Some((base_min_power, base_sys_amp))) = (self.mfg.unlocked, self.mfg.base) {
            if self.mfg.min_power != base_min_power {
                b.set_min_power(self.mfg.min_power);
            }
            if self.mfg.sys_amp != base_sys_amp {
                b.set_sys_amp(self.mfg.sys_amp);
            }
        }
        Some(b)
    }

    fn write_clicked(&mut self) {
        if self.is_v1() {
            // v1 programmer: the block as read, with only the edited settings changed
            if let Some(b) = self.v1.agf_block_to_write() {
                self.send(Cmd::AgfWrite(b));
            } else if let Some(b) = self.v1.block_to_write() {
                self.send(Cmd::V1Write(b));
            }
            return;
        }
        let Some(b) = self.block_to_write() else { return };
        if self.mfg.count() == 0 {
            self.send(Cmd::Write(b));
            return;
        }
        // Manufacturer values are part of this write: ask once more, and name every value.
        let (base_min_power, base_sys_amp) = self.mfg.base.unwrap_or_default();
        let (min_power_changed, sys_amp_changed) = self.mfg.changed();
        let mut lines = String::new();
        if min_power_changed {
            lines += &format!("    MinPower: {base_min_power} -> {}\n", self.mfg.min_power);
        }
        if sys_amp_changed {
            lines += &format!("    SysAmp: {base_sys_amp} -> {}\n", self.mfg.sys_amp);
        }
        let others = self.dirty().count();
        let also = if others > 0 { format!("\n{others} other changed setting(s) are written at the same time.\n") } else { String::new() };
        self.mfg_write = Some(MfgWrite {
            message: format!(
                "You are about to write manufacturer-restricted values to the servo:\n\n{lines}{also}\nThey are untested here and their meaning is unknown. A wrong value can permanently damage the servo, and nothing can undo it.\n\nTip: File > Save settings to library... keeps a copy of what the servo holds now (without these manufacturer edits)."
            ),
            block: b,
        });
    }

    /// Loads settings into the window. Only the editable settings are taken: nothing is sent to the servo until Write, the
    /// serial, date and every other byte (including the manufacturer values) are never taken from the settings.
    fn apply_loaded_settings(&mut self, file: SettingsFile, source: &str) {
        if !file.model.eq_ignore_ascii_case(&self.model) {
            self.status = format!("These settings are for {}, but the servo is {}. Nothing was loaded.", file.model, self.model);
            self.log(self.status.clone());
            return;
        }
        let loaded = EditableSettings::from_block(&file.block);
        let before = self.s.clone();
        let keep_sensitivity = loaded.sensitivity.is_none();
        self.s = loaded;
        if keep_sensitivity {
            self.s.sensitivity = before.sensitivity; // an unknown value in the settings is never applied
        }
        self.status = if self.has_changes() {
            format!("Loaded {source}. The values are in the window; click Write to send them to the servo.")
        } else {
            format!("Loaded {source}. It matches what the servo already has.")
        };
        self.log(self.status.clone());
    }

    // ---- the settings library ---------------------------------------------------------------------------

    /// File > Save settings to library...: asks for a name (suggesting the model's name, made unique).
    fn open_save_to_library(&mut self) {
        let Some(library) = &self.library else { return };
        let suggestion = if self.model.is_empty() || self.model == "-" { "Settings" } else { self.model.as_str() };
        self.save_to_library = Some(SaveToLibrary { name: library.unique_name(suggestion), error: String::new() });
    }

    fn save_to_library_window(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.save_to_library.as_ref() else { return };
        let mut name = dialog.name.clone();
        let error = dialog.error.clone();
        let mut choice = None;
        egui::Window::new("Save settings to library").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width(window_width(ctx, 420.0));
            ui.label("Name for these settings:");
            let edit = ui.add(egui::TextEdit::singleline(&mut name).desired_width(ui.available_width().min(380.0)));
            touch::tap_text(&edit, &mut name, "Name for these settings", false);
            if !error.is_empty() {
                ui.label(RichText::new(&error).color(danger_text(ui.visuals().dark_mode)));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    choice = Some(false);
                }
                if ui.button(RichText::new("Save").strong()).clicked() || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                    choice = Some(true);
                }
            });
        });
        if let Some(d) = self.save_to_library.as_mut() {
            d.name = name.clone();
        }
        match choice {
            Some(false) => self.save_to_library = None,
            Some(true) => {
                let (Some(library), Some(block)) = (self.library.clone(), self.edited_block()) else { return };
                let file = SettingsFile { model: self.model.clone(), firmware: self.firmware.clone(), block };
                match library.save(&name, &file) {
                    Ok(saved) => {
                        self.save_to_library = None;
                        self.status = format!("Saved the settings to the library as \"{saved}\".");
                        self.log(self.status.clone());
                    }
                    Err(e) => {
                        if let Some(d) = self.save_to_library.as_mut() {
                            d.error = e.to_string();
                        }
                    }
                }
            }
            None => {}
        }
    }

    /// File > Settings library...
    fn open_library(&mut self) {
        let Some(library) = &self.library else { return };
        self.library_window = Some(LibraryWindow { entries: library.list(), selected: None, action: LibraryAction::None, notice: String::new() });
    }

    fn library_window_ui(&mut self, ctx: &egui::Context) {
        enum Do {
            Load,
            StartRename,
            RenameTo(String),
            CancelAction,
            Export,
            StartDelete,
            Delete,
            Import,
            Close,
        }
        let (Some(mut state), Some(library)) = (self.library_window.take(), self.library.clone()) else { return };
        let can_load = self.servo_present && self.block.is_some();
        let selected_name = state.selected.and_then(|i| state.entries.get(i)).map(|e| e.name.clone());
        let entries = state.entries.clone();
        let mut todo = None;
        egui::Window::new("Settings library").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width(window_width(ctx, 540.0));
            ui.set_min_width(window_width(ctx, 540.0).min(300.0));
            ui.label("Saved settings").on_hover_text(format!("Stored in: {}", library.dir().display()));
            ui.add_space(2.0);
            if entries.is_empty() {
                ui.label("The library is empty. Use File > Save settings to library... to add the current settings.");
            } else {
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for (i, e) in entries.iter().enumerate() {
                        let text = format!("{}   ({}, firmware {})", e.name, e.model, e.firmware);
                        if ui.selectable_label(state.selected == Some(i), text).clicked() {
                            state.selected = Some(i);
                            state.action = LibraryAction::None;
                            state.notice.clear();
                        }
                    }
                });
            }
            if !state.notice.is_empty() {
                ui.add_space(4.0);
                ui.label(&state.notice);
            }
            ui.add_space(8.0);
            match &mut state.action {
                LibraryAction::None => {
                    ui.horizontal_wrapped(|ui| {
                        let has = selected_name.is_some();
                        if ui.add_enabled(has && can_load, Button::new("Load")).clicked() {
                            todo = Some(Do::Load);
                        }
                        if ui.add_enabled(has, Button::new("Rename...")).clicked() {
                            todo = Some(Do::StartRename);
                        }
                        if ui.add_enabled(has, Button::new("Export...")).clicked() {
                            todo = Some(Do::Export);
                        }
                        if ui.add_enabled(has, Button::new("Delete...")).clicked() {
                            todo = Some(Do::StartDelete);
                        }
                        if ui.button("Import file...").clicked() {
                            todo = Some(Do::Import);
                        }
                        if ui.button("Close").clicked() {
                            todo = Some(Do::Close);
                        }
                    });
                    if selected_name.is_some() && !can_load {
                        ui.label(RichText::new("Connect a servo to load these settings.").italics());
                    }
                }
                LibraryAction::Rename(text) => {
                    ui.label(format!("New name for \"{}\":", selected_name.clone().unwrap_or_default()));
                    let edit = ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width().min(400.0)));
                    touch::tap_text(&edit, text, "New name", false);
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Cancel").clicked() {
                            todo = Some(Do::CancelAction);
                        }
                        if ui.button(RichText::new("Rename").strong()).clicked() || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                            todo = Some(Do::RenameTo(text.clone()));
                        }
                    });
                }
                LibraryAction::ConfirmDelete => {
                    ui.label(format!("Delete \"{}\" from the library? This cannot be undone.", selected_name.clone().unwrap_or_default()));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Cancel").clicked() {
                            todo = Some(Do::CancelAction);
                        }
                        if ui.button(RichText::new("Delete").strong()).clicked() {
                            todo = Some(Do::Delete);
                        }
                    });
                }
            }
        });

        let mut close = false;
        let reselect = |state: &mut LibraryWindow, name: &str| {
            state.entries = library.list();
            state.selected = state.entries.iter().position(|e| e.name == name);
        };
        match (todo, selected_name) {
            (Some(Do::Close), _) => close = true,
            (Some(Do::CancelAction), _) => state.action = LibraryAction::None,
            (Some(Do::Import), _) => {
                if let Some(path) = platform::pick_file("Import settings file", "Axon settings (*.axoncfg)", &[settings_file::EXTENSION]) {
                    match library.import(&path) {
                        Ok(name) => {
                            reselect(&mut state, &name);
                            state.action = LibraryAction::None;
                            state.notice = format!("Imported as \"{name}\".");
                        }
                        Err(e) => state.notice = e.to_string(),
                    }
                }
            }
            (Some(Do::Load), Some(name)) => match library.load(&name) {
                Ok(file) => {
                    close = true;
                    self.apply_loaded_settings(file, &format!("\"{name}\" from the library"));
                }
                Err(e) => state.notice = e.to_string(),
            },
            (Some(Do::StartRename), Some(name)) => state.action = LibraryAction::Rename(name),
            (Some(Do::RenameTo(new_name)), Some(name)) => match library.rename(&name, &new_name) {
                Ok(renamed) => {
                    reselect(&mut state, &renamed);
                    state.action = LibraryAction::None;
                    state.notice = format!("Renamed to \"{renamed}\".");
                }
                Err(e) => state.notice = e.to_string(),
            },
            (Some(Do::Export), Some(name)) => {
                let suggested = format!("{name}.{}", settings_file::EXTENSION);
                if let Some(target) = platform::save_target("Export settings", &suggested, "Axon settings (*.axoncfg)", &[settings_file::EXTENSION]) {
                    state.notice = match library.export(&name, target.path()).map_err(|e| e.to_string()).and_then(|()| target.finish()) {
                        Ok(where_to) => format!("Exported \"{name}\" to {where_to}"),
                        Err(e) => e,
                    };
                }
            }
            (Some(Do::StartDelete), Some(_)) => state.action = LibraryAction::ConfirmDelete,
            (Some(Do::Delete), Some(name)) => match library.delete(&name) {
                Ok(()) => {
                    state.entries = library.list();
                    state.selected = None;
                    state.action = LibraryAction::None;
                    state.notice = format!("Deleted \"{name}\".");
                }
                Err(e) => state.notice = e.to_string(),
            },
            _ => {}
        }
        if !close {
            self.library_window = Some(state);
        }
    }

    fn start_flash(&mut self, recover: bool) {
        let Some(path) = platform::pick_file("Choose a firmware file (.sfm or .sfw)", "Axon firmware (*.sfm, *.sfw)", &["sfm", "sfw"]) else {
            return;
        };
        let image = match SfmFile::load(&path) {
            Ok(i) => i,
            Err(e) => {
                self.status = format!("Not a usable firmware file: {e}");
                self.log(self.status.clone());
                return;
            }
        };
        let file = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.confirm_flash(image, file, recover);
    }

    fn jingle_window(&mut self, ctx: &egui::Context) {
        let Some(editor) = self.jingle_editor.as_mut() else { return };
        match jingle_ui::show(ctx, editor) {
            jingle_ui::Outcome::Open => {}
            jingle_ui::Outcome::Cancel => self.jingle_editor = None,
            jingle_ui::Outcome::Save(prefs) => {
                self.jingle = prefs;
                self.jingle_editor = None;
                self.save_jingle_prefs();
                let state = if self.jingle.enabled { "will be patched into every Servo Mode flash" } else { "is saved but patching is off" };
                self.log(format!("Startup jingle '{}' {state}.", self.jingle.title()));
            }
        }
    }

    /// Checks the image against the servo and asks the user to confirm. `source` names where it came from (a file name
    /// or the built-in firmware). Used for picked files and built-in firmware alike.
    fn confirm_flash(&mut self, image: SfmFile, source: String, recover: bool) {
        if recover {
            // Recover first checks that the bootloader answers (nothing is written); the confirmation box follows
            // only if it does, see `Event::BootloaderChecked`.
            self.status = "Checking the bootloader...".into();
            self.log(self.status.clone());
            self.send(Cmd::CheckBootloader { image: Box::new(image), source });
            return;
        }
        self.build_confirm(image, source, recover, String::new());
    }

    /// Builds the confirmation box. `bootloader_note` is the result of the Recover pre-check (empty for a normal flash).
    fn build_confirm(&mut self, image: SfmFile, source: String, recover: bool, bootloader_note: String) {
        let servo_model = self.servo_model();
        if !recover && !servo_model.eq_ignore_ascii_case(&image.model) {
            self.status = format!(
                "Firmware is for {} but the servo is {}. Nothing was changed.",
                image.model,
                if servo_model.is_empty() { "unknown".to_string() } else { servo_model }
            );
            self.log(self.status.clone());
            return;
        }
        let mut image = image;
        let mut jingle_note = String::new();
        if self.jingle.enabled && !recover && !self.is_v1() {
            let applied = self.jingle.resolve().and_then(|(j, _)| jingle::apply(&image, &j, self.jingle.scale_percent));
            match applied {
                Ok((patched, _)) => {
                    image = patched;
                    jingle_note = format!("\nCustom startup jingle patched in: {}", self.jingle.title());
                }
                Err(jingle::JingleError::NotSupported(why)) => jingle_note = format!("\nNo custom jingle added: {why}."),
                Err(e) => {
                    self.status = format!("The startup jingle was not added and nothing was changed: {e}");
                    self.log(self.status.clone());
                    return;
                }
            }
        }
        let (lo, hi) = image.address_range();
        let what = format!(
            "{source}{jingle_note}\nModel {}, bootloader {}, {} pages, {} records (0x{lo:04X}..0x{hi:04X}).",
            image.model,
            image.bootloader_id,
            image.erase_pages.len(),
            image.records.len()
        );
        let what = if bootloader_note.is_empty() { what } else { format!("{what}\n{bootloader_note}") };
        self.confirm = Some(if recover {
            Confirm {
                title: "Recover servo".into(),
                message: format!(
                    "{what}\n\nUse this only when the servo does not respond. The programmer will put the servo into its update mode and write this firmware, replacing everything on it, including its settings.\n\nDo not unplug the programmer or the servo, and do not let the {THIS_DEVICE} sleep, until it says Done. If it fails, run Recover again with the same firmware."
                ),
                button: "Recover".into(),
                image: Box::new(image),
                recover,
            }
        } else {
            Confirm {
                title: "Flash firmware".into(),
                message: format!(
                    "{what}\n\nThis erases the servo's current firmware and settings and writes this firmware.\n\nDo not unplug anything or let the {THIS_DEVICE} sleep until it says Done. If it fails, use Recover to try again."
                ),
                button: "Flash".into(),
                image: Box::new(image),
                recover,
            }
        });
    }
}

/// A re-read of the servo after the programmer's joystick set a new zero. The programmer may still be writing when its
/// telemetry flips to the zero-set state, so the first read comes a moment later and is retried while the neutral
/// still reads as before.
struct ZeroRefresh {
    due: Option<Instant>,
    retries: u8,
}

/// Which fields differ from what the servo held when it was read. These are exactly the fields Write will send.
#[derive(Default, Clone, Copy)]
struct Dirty {
    sensitivity: bool,
    damping: bool,
    pwm_power: bool,
    inversion: bool,
    soft_start: bool,
    signal_type: bool,
    lose_signal: bool,
    startup_beep: bool,
    left: bool,
    right: bool,
    neutral: bool,
    ol_seconds: [bool; 3],
    ol_percent: [bool; 3],
}

impl Dirty {
    fn count(&self) -> usize {
        let single = [self.sensitivity, self.damping, self.pwm_power, self.inversion, self.soft_start, self.signal_type, self.lose_signal, self.startup_beep, self.left, self.right, self.neutral];
        single.iter().chain(&self.ol_seconds).chain(&self.ol_percent).filter(|c| **c).count()
    }
}

/// A row label. A changed setting is bold, orange and ends in "*" (the colour is never the only sign).
fn field_label(ui: &mut egui::Ui, text: &str, changed: bool) {
    if changed {
        ui.label(RichText::new(format!("{text} *")).strong().color(changed_color(ui.visuals().dark_mode)));
    } else {
        ui.label(text);
    }
}

impl App {
    fn dirty(&self) -> Dirty {
        let Some(b) = self.base.as_ref() else { return Dirty::default() };
        let s = &self.s;
        Dirty {
            sensitivity: s.sensitivity != b.sensitivity,
            damping: s.damping != b.damping,
            pwm_power: s.pwm_power != b.pwm_power,
            inversion: s.inversion != b.inversion,
            soft_start: s.soft_start != b.soft_start,
            signal_type: s.signal_type != b.signal_type,
            lose_signal: s.lose_signal != b.lose_signal,
            startup_beep: s.startup_beep != b.startup_beep,
            left: s.left_range != b.left_range,
            right: s.right_range != b.right_range,
            neutral: s.neutral != b.neutral,
            ol_seconds: std::array::from_fn(|i| s.over_load_seconds[i] != b.over_load_seconds[i]),
            ol_percent: std::array::from_fn(|i| s.over_load_percent[i] != b.over_load_percent[i]),
        }
    }

    /// Why the settings cannot be used right now, if they cannot.
    fn disabled_reason(&self) -> Option<&'static str> {
        if self.flashing {
            Some("A firmware update is running.")
        } else if self.modal_open() {
            Some("Waiting for your answer to the question on screen.")
        } else if !self.connected {
            Some("The programmer is not connected. Click Connect.")
        } else if !self.servo_present {
            Some("No servo detected. Plug a servo into the programmer.")
        } else if self.block.is_none() {
            Some("Reading the servo's settings...")
        } else {
            None
        }
    }

    fn revert_clicked(&mut self) {
        if self.is_v1() {
            self.v1.revert();
            self.status = "Changes discarded. The window shows what the servo holds.".into();
            return;
        }
        self.mfg.revert();
        if let Some(b) = self.base.clone() {
            self.s = b;
            self.status = "Changes discarded. The window shows what the servo holds.".into();
        }
    }

    /// A question or warning is on screen: the rest of the window waits for the answer.
    fn modal_open(&self) -> bool {
        self.confirm.is_some() || self.picker.is_some() || self.mfg.warning.is_some() || self.mfg_write.is_some() || self.library_window.is_some() || self.save_to_library.is_some() || self.jingle_editor.is_some()
    }

    // ---- menu bar ---------------------------------------------------------------------------------------
    fn menu_bar(&mut self, ctx: &egui::Context, idle: bool) {
        let can_use = self.servo_present && idle && self.block.is_some();
        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                if is_narrow(ctx) {
                    // a phone: pack the menus so the logo still fits at the right
                    ui.spacing_mut().button_padding.x = 5.0;
                    ui.spacing_mut().item_spacing.x = 2.0;
                }
                ui.menu_button("File", |ui| {
                    if ui.add_enabled(can_use && self.library.is_some(), Button::new("Save settings to library...")).clicked() {
                        ui.close_menu();
                        self.open_save_to_library();
                    }
                    if ui.add_enabled(idle && self.library.is_some(), Button::new("Settings library...")).clicked() {
                        ui.close_menu();
                        self.open_library();
                    }
                    ui.separator();
                    if ui.button("Quit").clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                ui.menu_button("Servo", |ui| {
                    if ui.add_enabled(!self.connected && idle, Button::new("Connect")).clicked() {
                        ui.close_menu();
                        self.send(Cmd::Connect { simulator: self.simulator, sim_v1: self.sim_v1 });
                    }
                    if ui.add_enabled(self.connected && idle, Button::new("Disconnect")).clicked() {
                        ui.close_menu();
                        self.send(Cmd::Disconnect);
                    }
                    ui.separator();
                    if ui.add_enabled(self.servo_present && idle, Button::new("Read from servo")).clicked() {
                        ui.close_menu();
                        self.send(Cmd::Read);
                    }
                    let has_block = self.block.is_some() || (self.is_v1() && (self.v1.block.is_some() || self.v1.agf.is_some()));
                    if ui.add_enabled(self.servo_present && idle && has_block && self.has_changes(), Button::new("Write to servo")).clicked() {
                        ui.close_menu();
                        self.write_clicked();
                    }
                    ui.separator();
                    if ui.add_enabled(self.servo_present && idle && self.can_flash_here(), Button::new("Flash firmware...")).clicked() {
                        ui.close_menu();
                        self.open_picker(false);
                    }
                    if ui.add_enabled(self.connected && idle, Button::new("Recover servo...")).clicked() {
                        ui.close_menu();
                        self.open_picker(true);
                    }
                });
                ui.menu_button("Manufacturer", |ui| {
                    if self.mfg.unlocked {
                        if ui.add_enabled(idle, Button::new("Lock manufacturer settings")).clicked() {
                            ui.close_menu();
                            self.mfg.lock();
                            self.log("Manufacturer settings locked. Manufacturer edits that were not written were discarded.");
                        }
                    } else if ui.add_enabled(idle, Button::new("Unlock manufacturer settings...")).clicked() {
                        ui.close_menu();
                        self.mfg.warning = Some(1);
                    }
                });
                ui.menu_button("Jingle", |ui| {
                    if ui.checkbox(&mut self.jingle.enabled, "Patch my jingle into every flash").on_hover_text(jingle_ui::HELP_PATCH).changed() {
                        self.save_jingle_prefs();
                    }
                    if ui.add_enabled(idle, Button::new("Edit jingle...")).clicked() {
                        ui.close_menu();
                        self.jingle_editor = Some(jingle_ui::Editor::new(self.jingle.clone()));
                    }
                });
                if self.simulator {
                    ui.menu_button("Simulator", |ui| {
                        if ui.checkbox(&mut self.sim_servo, "Servo plugged in").changed() {
                            self.send(Cmd::SimServoPlugged(self.sim_servo));
                        }
                        if ui.add_enabled(self.connected, Button::new("Press the programmer's joystick")).clicked() {
                            ui.close_menu();
                            self.send(Cmd::SimPressJoystick);
                        }
                    });
                }
                theme::appearance_menu(ui);
                if let Some(logo) = &self.logo {
                    if is_narrow(ctx) {
                        theme::logo_at_right(ui, logo, 14.0);
                    } else {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| theme::logo(ui, logo, 18.0));
                    }
                }
            });
        });
    }

    // ---- toolbar ----------------------------------------------------------------------------------------
    fn toolbar(&mut self, ctx: &egui::Context, idle: bool) {
        let dirty = if self.is_v1() { self.v1.changes() } else { self.dirty().count() + self.mfg.count() };
        let has_block = self.block.is_some() || (self.is_v1() && (self.v1.block.is_some() || self.v1.agf.is_some()));
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!self.connected && idle, Button::new("Connect")).clicked() {
                    self.send(Cmd::Connect { simulator: self.simulator, sim_v1: self.sim_v1 });
                }
                if ui.add_enabled(self.connected && idle, Button::new("Disconnect")).clicked() {
                    self.send(Cmd::Disconnect);
                }
                // The simulator is for trying the program without hardware; the Android app is only for the real programmer.
                #[cfg(any(not(target_os = "android"), feature = "sim-ui"))]
                ui.add_enabled(!self.connected, egui::Checkbox::new(&mut self.simulator, "Use simulator"));
                if self.simulator {
                    ui.add_enabled(!self.connected, egui::Checkbox::new(&mut self.sim_v1, "v1")).on_hover_text("Simulate a v1 programmer and servo instead of a v2 (MK2) one.");
                }
                ui.separator();
                if ui.add_enabled(self.servo_present && idle, Button::new("Read")).on_hover_text("Read from servo: read the servo's settings into the window. Changes you have not written are lost.").clicked() {
                    self.send(Cmd::Read);
                }
                let write_label = if dirty > 0 { format!("Write ({dirty})") } else { "Write".to_string() };
                let write = ui
                    .add_enabled(self.servo_present && idle && has_block && dirty > 0, Button::new(write_label))
                    .on_hover_text("Send only the settings marked * to the servo. Each write erases and reprograms a flash page on the servo. Nothing to write until you change a setting.");
                if write.clicked() {
                    self.write_clicked();
                }
                if ui.add_enabled(dirty > 0 && idle, Button::new("Revert")).on_hover_text("Put the window back to what the servo holds. Nothing is sent.").clicked() {
                    self.revert_clicked();
                }
                ui.separator();
                if ui.add_enabled(self.servo_present && idle && self.can_flash_here(), Button::new("Flash...")).on_hover_text("Flash firmware: flash a .sfm file to the detected servo (the model must match).").clicked() {
                    self.open_picker(false);
                }
                if ui.add_enabled(self.connected && idle, Button::new("Recover...")).on_hover_text("Recover servo: for a servo that no longer answers: flash a .sfm file through the programmer's update mode.").clicked() {
                    self.open_picker(true);
                }
            });
            if self.flashing {
                ui.add_space(2.0);
                ui.add(egui::ProgressBar::new(self.flash_fraction).text(format!("Firmware update: {}", self.flash_phase)).desired_width(ui.available_width()));
                ui.colored_label(danger_text(ui.visuals().dark_mode), &format!("Do not unplug the programmer or the servo, and do not let the {} sleep, until this says Done.", if cfg!(target_os = "android") { "phone" } else { "computer" }));
            }
            ui.add_space(2.0);
        });
    }

    // ---- status bar -------------------------------------------------------------------------------------
    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                let programmer = match (self.connected, self.simulator) {
                    (true, true) => "connected (simulator)",
                    (true, false) => "connected",
                    (false, _) => "not connected",
                };
                ui.label(format!("Programmer: {programmer}"));
                ui.separator();
                let servo = if self.servo_present {
                    if self.block.is_some() {
                        format!("{} (firmware {})", self.model, self.firmware)
                    } else {
                        "detected, reading settings...".to_string()
                    }
                } else {
                    "none".to_string()
                };
                ui.label(format!("Servo: {servo}"));
                ui.separator();
                if self.status == self.status_ok {
                    ui.label(RichText::new(&self.status).color(SUCCESS_GREEN).strong());
                } else {
                    ui.label(&self.status);
                }
            });
            ui.add_space(2.0);
        });
    }

    /// The log, as a box at the top of the left column: as wide as the Servo box under it.
    fn log_box(&mut self, ui: &mut egui::Ui) {
        group_box(ui, "Log", None, |ui| {
            egui::ScrollArea::vertical().id_salt("log").auto_shrink([false, false]).max_height(LOG_HEIGHT).stick_to_bottom(true).show(ui, |ui| {
                for line in &self.log {
                    if line.contains("Bootloader responded:") {
                        ui.monospace(RichText::new(line).color(SUCCESS_GREEN));
                    } else {
                        ui.monospace(line);
                    }
                }
            });
        });
    }

    // ---- left column: the servo and its settings ----------------------------------------------------------
    fn settings_column(&mut self, ui: &mut egui::Ui, editable: bool, dirty: Dirty) {
        if !self.stacked {
            self.log_box(ui);
        }

        group_box(ui, "Servo", None, |ui| {
            egui::Grid::new("identity").num_columns(4).spacing([16.0, 2.0]).show(ui, |ui| {
                ui.label("Model");
                ui.strong(&self.model);
                ui.label("Firmware");
                ui.strong(&self.firmware);
                ui.end_row();
                ui.label("Serial");
                ui.label(&self.serial);
                ui.label("Made");
                ui.label(&self.manufactured);
                ui.end_row();
            });
        });

        group_box(ui, "Settings", Some(HELP_SETTINGS), |ui| {
            if let Some(why) = self.disabled_reason() {
                ui.label(RichText::new(why).italics());
                ui.add_space(2.0);
            }
            ui.add_enabled_ui(editable, |ui| {
                egui::Grid::new("settings").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
                    field_label(ui, "Sensitivity", dirty.sensitivity);
                    let text = self.s.sensitivity.map(|s| s.label()).unwrap_or("unknown (custom firmware)");
                    egui::ComboBox::from_id_salt("sensitivity").selected_text(text).show_ui(ui, |ui| {
                        for s in Sensitivity::ALL {
                            ui.selectable_value(&mut self.s.sensitivity, Some(s), s.label());
                        }
                    });
                    ui.end_row();

                    field_label(ui, "Damping factor", dirty.damping);
                    let _ = slider_with_value(ui, &mut self.s.damping, 0.0..=255.0, 0, "", "Damping factor (0 to 255)");
                    ui.end_row();

                    field_label(ui, "PWM power", dirty.pwm_power);
                    let _ = slider_with_value(ui, &mut self.s.pwm_power, 0.0..=100.0, 1, " %", "PWM power (0 to 100 %)");
                    ui.end_row();

                    field_label(ui, "Inversion", dirty.inversion);
                    ui.checkbox(&mut self.s.inversion, "On");
                    ui.end_row();

                    field_label(ui, "Soft start", dirty.soft_start);
                    let ss_text = self.s.soft_start.map(|l| format!("Level {l}")).unwrap_or_else(|| "unknown (custom value)".into());
                    egui::ComboBox::from_id_salt("soft_start").selected_text(ss_text).show_ui(ui, |ui| {
                        for level in 1..=11u8 {
                            ui.selectable_value(&mut self.s.soft_start, Some(level), format!("Level {level}"));
                        }
                    });
                    ui.end_row();

                    // Special signal modes: off by default, red when enabled; at most one at a time.
                    field_label(ui, "Special signal", dirty.signal_type);
                    let stacked = self.stacked;
                    let mut buttons = |ui: &mut egui::Ui| {
                        for t in [SignalType::FutabaSr, SignalType::SanwaSr, SignalType::FutabaUr] {
                            let on = self.s.signal_type == Some(t);
                            if red_toggle(ui, on, t.label()).clicked() {
                                self.s.signal_type = Some(if on { SignalType::Standard } else { t });
                            }
                        }
                        if self.s.signal_type.is_none() {
                            ui.label("unknown (custom value)");
                        }
                    };
                    // On a phone the three buttons do not fit in a row: stack them.
                    if stacked {
                        ui.vertical(|ui| buttons(ui));
                    } else {
                        ui.horizontal(|ui| buttons(ui));
                    }
                    ui.end_row();

                    field_label(ui, "On signal loss", dirty.lose_signal);
                    let ls_text = self.s.lose_signal.map(|m| m.label().to_string()).unwrap_or_else(|| "unknown (custom value)".into());
                    egui::ComboBox::from_id_salt("lose_signal").selected_text(ls_text).show_ui(ui, |ui| {
                        for m in LoseSignal::ALL {
                            ui.selectable_value(&mut self.s.lose_signal, Some(m), m.label());
                        }
                    });
                    ui.end_row();

                    field_label(ui, "Startup beep", dirty.startup_beep);
                    if red_toggle(ui, self.s.startup_beep, if self.s.startup_beep { "On" } else { "Off" }).clicked() {
                        self.s.startup_beep = !self.s.startup_beep;
                    }
                    ui.end_row();
                });
            });
        });

        group_box(ui, "Over load protection", Some(HELP_OVERLOAD), |ui| {
            ui.add_enabled_ui(editable, |ui| {
                egui::Grid::new("overload").num_columns(3).spacing([18.0, 3.0]).show(ui, |ui| {
                    ui.label("");
                    ui.label(RichText::new("Time").strong());
                    ui.label(RichText::new("Power limit").strong());
                    ui.end_row();
                    for i in 0..3 {
                        field_label(ui, &format!("Level {}", i + 1), dirty.ol_seconds[i] || dirty.ol_percent[i]);
                        let r = ui.add(egui::DragValue::new(&mut self.s.over_load_seconds[i]).speed(touch::drag_speed(0.1)).range(0.5..=19.5).fixed_decimals(1).suffix(" s"));
                        touch::tap_number(&r, &mut self.s.over_load_seconds[i], 0.5, 19.5, &format!("Level {} time (s)", i + 1));
                        let r = ui.add(egui::DragValue::new(&mut self.s.over_load_percent[i]).speed(touch::drag_speed(0.5)).range(10.0..=100.0).fixed_decimals(0).suffix(" %"));
                        touch::tap_number(&r, &mut self.s.over_load_percent[i], 10.0, 100.0, &format!("Level {} power limit (%)", i + 1));
                        ui.end_row();
                    }
                });
            });
        });


        if self.mfg.unlocked {
            let (min_power_changed, sys_amp_changed) = self.mfg.changed();
            group_box(ui, "Manufacturer settings", Some(HELP_MANUFACTURER), |ui| {
                ui.label(RichText::new("Unlocked. Untested: a wrong value can permanently damage the servo.").strong().color(danger_text(ui.visuals().dark_mode)));
                ui.add_enabled_ui(editable, |ui| {
                    egui::Grid::new("manufacturer").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
                        field_label(ui, "MinPower", min_power_changed);
                        let r = ui.add(egui::DragValue::new(&mut self.mfg.min_power).range(0..=255).speed(touch::drag_speed(1.0)));
                        touch::tap_number(&r, &mut self.mfg.min_power, 0.0, 255.0, "MinPower (0 to 255)");
                        ui.end_row();
                        field_label(ui, "SysAmp", sys_amp_changed);
                        let r = ui.add(egui::DragValue::new(&mut self.mfg.sys_amp).range(0..=255).speed(touch::drag_speed(1.0)));
                        touch::tap_number(&r, &mut self.mfg.sys_amp, 0.0, 255.0, "SysAmp (0 to 255)");
                        ui.end_row();
                    });
                });
                if ui.button("Lock again").clicked() {
                    self.mfg.lock();
                    self.log("Manufacturer settings locked. Manufacturer edits that were not written were discarded.");
                }
            });
        }
    }

    // ---- right column: travel, position, current ------------------------------------------------------------
    fn monitor_column(&mut self, ui: &mut egui::Ui, editable: bool, dirty: Dirty) {
        group_box(ui, "Travel", Some(HELP_TRAVEL), |ui| {
            ui.vertical_centered(|ui| {
                range_gauge(ui, &mut self.gauge, &mut self.s.left_range, &mut self.s.right_range, self.s.neutral, self.live_pulse, editable);
            });
            ui.add_enabled_ui(editable, |ui| {
                if self.stacked {
                    // A phone: one value per row, so nothing runs past the edge.
                    ui.horizontal(|ui| {
                        field_label(ui, "Left range", dirty.left);
                        step_value(ui, &mut self.s.left_range, 10.0, 255.0, false);
                    });
                    ui.horizontal(|ui| {
                        field_label(ui, "Right range", dirty.right);
                        step_value(ui, &mut self.s.right_range, 10.0, 255.0, false);
                    });
                } else {
                    ui.horizontal(|ui| {
                        field_label(ui, "Left range", dirty.left);
                        step_value(ui, &mut self.s.left_range, 10.0, 255.0, false);
                        ui.add_space(24.0);
                        field_label(ui, "Right range", dirty.right);
                        step_value(ui, &mut self.s.right_range, 10.0, 255.0, false);
                    });
                }
                ui.horizontal(|ui| {
                    field_label(ui, "Center offset", dirty.neutral);
                    step_value(ui, &mut self.s.neutral, -NEUTRAL_LIMIT, NEUTRAL_LIMIT, true);
                    if ui.button("Reset").clicked() {
                        self.s.neutral = 0.0;
                    }
                });
            });
        });

        group_box(ui, "Position control", Some(HELP_POSITION), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Controlled by");
                ui.strong(&self.control_text);
                if self.stacked {
                    ui.end_row();
                } else {
                    ui.add_space(14.0);
                }
                ui.label("Output pulse");
                ui.add(egui::ProgressBar::new((self.live_pulse - 500.0) / 2000.0).corner_radius(egui::CornerRadius::ZERO).desired_width(70.0));
                ui.label(format!("{:.0} us", self.live_pulse));
            });
            ui.add_space(4.0);
            ui.add_enabled_ui(self.servo_present && !self.flashing && !self.modal_open(), |ui| {
                if ui.checkbox(&mut self.position_enabled, "Take control from the joystick (this MOVES the servo)").changed() && self.position_enabled {
                    self.pulse = pulse::NEUTRAL_US as f32;
                    self.send(Cmd::TakeControl);
                }
                let stacked = self.stacked;
                ui.add_enabled_ui(self.position_enabled, |ui| {
                    egui::Grid::new("position").num_columns(if stacked { 1 } else { 2 }).spacing([12.0, 3.0]).show(ui, |ui| {
                        ui.label("Pulse");
                        if stacked {
                            ui.end_row();
                        }
                        if slider_with_value(ui, &mut self.pulse, 500.0..=2500.0, 0, " us", "Pulse (500 to 2500 us)") {
                            self.send(Cmd::SetPulse(self.pulse.round() as i32));
                        }
                        ui.end_row();
                        ui.label("Presets (us)");
                        if stacked {
                            ui.end_row();
                        }
                        ui.horizontal_wrapped(|ui| {
                            for p in pulse::PRESETS {
                                if ui.button(p.to_string()).clicked() {
                                    self.pulse = p as f32;
                                    self.send(Cmd::SetPulse(p as i32));
                                }
                            }
                        });
                        ui.end_row();
                        // Mode (0xA9): Manual, or Auto Level 1..8 = the programmer sweeps the servo by itself.
                        ui.label("Mode");
                        if stacked {
                            ui.end_row();
                        }
                        ui.horizontal_wrapped(|ui| {
                            let text = if self.mode == 0 { "Manual".to_string() } else { format!("Auto Level {}", self.mode) };
                            let before = self.mode;
                            egui::ComboBox::from_id_salt("mode").selected_text(text).show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.mode, 0, "Manual");
                                for l in 1..=8u8 {
                                    ui.selectable_value(&mut self.mode, l, format!("Auto Level {l}"));
                                }
                            });
                            if self.mode != before {
                                self.send(Cmd::SetMode(self.mode));
                            }
                            if self.mode != 0 {
                                ui.colored_label(danger_text(ui.visuals().dark_mode), "Sweeping: this MOVES the servo");
                            }
                        });
                        ui.end_row();
                    });
                });
            });
        });

        group_box(ui, "Current indication", Some(HELP_CURRENT), |ui| {
            let t = self.tele;
            egui::Grid::new("current").num_columns(4).spacing([16.0, 2.0]).show(ui, |ui| {
                ui.label("Output voltage");
                ui.strong(t.map(|t| format!("{:.1} V", t.voltage_v)).unwrap_or_else(|| "-".into()));
                ui.label("Peak current");
                ui.label(format!("{:.1} A", self.peaks.peak_current_a));
                ui.end_row();
                ui.label("Current");
                ui.strong(t.map(|t| format!("{:.2} A", t.current_a)).unwrap_or_else(|| "-".into()));
                ui.label("Peak power");
                ui.label(format!("{:.1} W", self.peaks.peak_power_w));
                ui.end_row();
                ui.label("Power");
                ui.strong(t.map(|t| format!("{:.1} W", t.power_w())).unwrap_or_else(|| "-".into()));
                ui.label("Power good");
                ui.strong(match t {
                    Some(t) if t.power_good => "Yes",
                    Some(_) => "No",
                    None => "-",
                });
                ui.end_row();
            });
            ui.add_space(4.0);
            current_bar(ui, t.map(|t| t.current_a).unwrap_or(0.0));
            if ui.small_button("Reset peaks").clicked() {
                self.peaks.reset();
            }
        });
    }

    /// Opens the "which firmware?" window.
    fn open_picker(&mut self, recover: bool) {
        self.picker = Some(Picker { recover, selected: None });
    }

    fn picker_window(&mut self, ctx: &egui::Context) {
        enum Choice {
            Cancel,
            File,
            Continue,
        }
        let Some((recover, mut selected)) = self.picker.as_ref().map(|p| (p.recover, p.selected)) else { return };
        let servo_model = self.servo_model();
        let v1 = self.is_v1();
        // A normal flash only offers the firmware for the connected servo. Recover cannot read the servo's model, so it
        // offers all of them and says so.
        let entries: Vec<usize> = (0..STOCK_FIRMWARE.len()).filter(|&i| STOCK_FIRMWARE[i].is_v1() == v1 && (recover || STOCK_FIRMWARE[i].model.eq_ignore_ascii_case(&servo_model))).collect();
        let mut choice = None;
        egui::Window::new(if recover { "Recover servo" } else { "Flash firmware" }).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width(window_width(ctx, 460.0));
            if recover {
                ui.label("The servo does not answer, so its model cannot be read. Pick the firmware that matches your servo, or choose a file.");
            } else if entries.is_empty() {
                let what = if servo_model.is_empty() { "this servo".to_string() } else { servo_model.clone() };
                ui.label(format!("There is no built-in firmware for {what}. Choose a file."));
            } else {
                ui.label(format!("Built-in firmware for {servo_model}:"));
            }
            ui.add_space(4.0);
            for &i in &entries {
                let f = &STOCK_FIRMWARE[i];
                let tag = self.stock_tags[i].as_deref().map(|t| format!("   (tag {t})")).unwrap_or_default();
                let name = if recover { f.title() } else { f.mode.to_string() };
                ui.radio_value(&mut selected, Some(i), format!("{name}{tag}"));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    choice = Some(Choice::Cancel);
                }
                if ui.button("Choose a file...").clicked() {
                    choice = Some(Choice::File);
                }
                if ui.add_enabled(selected.is_some(), Button::new(RichText::new("Continue").strong())).clicked() {
                    choice = Some(Choice::Continue);
                }
            });
        });
        if let Some(p) = self.picker.as_mut() {
            p.selected = selected;
        }
        match choice {
            Some(Choice::Cancel) => self.picker = None,
            Some(Choice::File) => {
                self.picker = None;
                self.start_flash(recover);
            }
            Some(Choice::Continue) => {
                let Some(i) = selected else { return };
                self.picker = None;
                let f = &STOCK_FIRMWARE[i];
                match f.load() {
                    Ok(image) => {
                        let tag = self.stock_tags[i].as_deref().map(|t| format!(", tag {t}")).unwrap_or_default();
                        self.confirm_flash(image, format!("Built-in firmware: {}{tag}", f.title()), recover);
                    }
                    Err(e) => {
                        self.status = format!("The built-in firmware could not be read: {e}");
                        self.log(self.status.clone());
                    }
                }
            }
            None => {}
        }
    }

    /// The three warnings (professional, then increasingly silly) and the extra question before a manufacturer write.
    fn manufacturer_windows(&mut self, ctx: &egui::Context) {
        if let Some(stage) = self.mfg.warning {
            let (title, body, back, go) = match stage {
                1 => ("Manufacturer settings: warning 1 of 3", WARNING_1, "Cancel", "I understand, continue"),
                2 => ("Manufacturer settings: warning 2 of 3", WARNING_2, "Take me back", "I like living dangerously"),
                _ => ("Manufacturer settings: warning 3 of 3", WARNING_3, "Take me back to safety", "Unlock manufacturer settings"),
            };
            let mut decision = None;
            egui::Window::new(title).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.set_max_width(window_width(ctx, 460.0));
                ui.label(body);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button(back).clicked() {
                        decision = Some(false);
                    }
                    if ui.button(RichText::new(go).strong()).clicked() {
                        decision = Some(true);
                    }
                });
            });
            match decision {
                Some(false) => self.mfg.warning = None,
                Some(true) if stage < 3 => self.mfg.warning = Some(stage + 1),
                Some(true) => {
                    self.mfg.warning = None;
                    self.mfg.unlocked = true;
                    self.log("Manufacturer settings unlocked for this session. A small candle was lit.");
                }
                None => {}
            }
        }

        if let Some(w) = &self.mfg_write {
            let message = w.message.clone();
            let mut decision = None;
            egui::Window::new("Write manufacturer settings").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.set_max_width(window_width(ctx, 460.0));
                ui.label(message);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        decision = Some(false);
                    }
                    if ui.button(RichText::new("Write").strong()).clicked() {
                        decision = Some(true);
                    }
                });
            });
            match decision {
                Some(true) => {
                    if let Some(w) = self.mfg_write.take() {
                        self.log("Writing manufacturer settings.");
                        self.send(Cmd::Write(w.block));
                    }
                }
                Some(false) => self.mfg_write = None,
                None => {}
            }
        }
    }

    fn confirm_window(&mut self, ctx: &egui::Context) {
        if let Some(c) = &self.confirm {
            let (title, message, button) = (c.title.clone(), c.message.clone(), c.button.clone());
            let mut decision: Option<bool> = None;
            egui::Window::new(title).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.set_max_width(window_width(ctx, 480.0));
                // One label per line so the Recover bootloader result can be green; blank lines keep their spacing.
                for line in message.split('\n') {
                    if line.is_empty() {
                        ui.add_space(ui.text_style_height(&egui::TextStyle::Body));
                    } else if line.starts_with("Bootloader check passed") {
                        ui.label(RichText::new(line).color(SUCCESS_GREEN).strong());
                    } else if line.starts_with("Bootloader check failed") || line.starts_with("You can still try") {
                        ui.label(RichText::new(line).color(egui::Color32::from_rgb(210, 50, 50)).strong());
                    } else {
                        ui.label(line);
                    }
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        decision = Some(false);
                    }
                    if ui.button(RichText::new(button).strong()).clicked() {
                        decision = Some(true);
                    }
                });
            });
            match decision {
                Some(true) => {
                    let c = self.confirm.take().expect("confirm is set");
                    self.position_enabled = false;
                    self.flashing = true;
                    self.flash_fraction = 0.0;
                    self.flash_phase = "Starting".into();
                    self.send(Cmd::Flash { image: c.image, recover: c.recover });
                }
                Some(false) => self.confirm = None,
                None => {}
            }
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        theme::clear_color(visuals)
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.ui(ctx);
    }
}

impl App {
    /// One frame of the whole window. (A plain method, so tests can drive the real layout.)
    fn ui(&mut self, ctx: &egui::Context) {
        self.handle_events();
        let read_now = match self.zero_refresh.as_mut() {
            Some(z) if z.due.is_some_and(|d| Instant::now() >= d) => {
                z.due = None;
                true
            }
            _ => false,
        };
        if read_now {
            self.send(Cmd::Read);
        }
        // The picker belongs to a state (servo present / programmer connected): close it if that went away.
        if self.picker.as_ref().is_some_and(|p| (p.recover && !self.connected) || (!p.recover && !self.servo_present)) {
            self.picker = None;
        }
        if self.mfg_write.is_some() && !self.servo_present {
            self.mfg_write = None;
        }
        let idle = !self.flashing && !self.modal_open();
        let editable = self.servo_present && idle;
        let dirty = self.dirty();

        // On a phone the window runs under the status bar and the gesture bar: keep clear of both.
        #[cfg(target_os = "android")]
        {
            let (top, bottom) = platform::insets_points(ctx.pixels_per_point());
            egui::TopBottomPanel::top("inset_top").exact_height(top).frame(egui::Frame::NONE).show_separator_line(false).show(ctx, |_| {});
            egui::TopBottomPanel::bottom("inset_bottom").exact_height(bottom).frame(egui::Frame::NONE).show_separator_line(false).show(ctx, |_| {});
        }
        self.menu_bar(ctx, idle);
        self.toolbar(ctx, idle);
        self.status_bar(ctx);

        self.stacked = is_narrow(ctx);
        if self.stacked {
            // A phone: the two columns are stacked into one that scrolls.
            egui::CentralPanel::default().show(ctx, |ui| {
                egui::ScrollArea::vertical().id_salt("stack").auto_shrink([false, false]).show(ui, |ui| {
                    if self.is_v1() {
                        self.log_box(ui);
                        v1_ui::settings_panel(ui, &mut self.v1, editable);
                        v1_ui::monitor_note(ui);
                    } else {
                        self.settings_column(ui, editable, dirty);
                        self.monitor_column(ui, editable, dirty);
                        self.log_box(ui);
                    }
                });
            });
        } else {
            egui::SidePanel::left("settings_column").resizable(false).exact_width(358.0).show(ctx, |ui| {
                egui::ScrollArea::vertical().id_salt("left").auto_shrink([false, false]).show(ui, |ui| {
                    if self.is_v1() {
                        self.log_box(ui);
                        v1_ui::settings_panel(ui, &mut self.v1, editable);
                    } else {
                        self.settings_column(ui, editable, dirty)
                    }
                });
            });
            egui::CentralPanel::default().show(ctx, |ui| {
                egui::ScrollArea::vertical().id_salt("right").auto_shrink([false, false]).show(ui, |ui| {
                    if self.is_v1() {
                        v1_ui::monitor_note(ui)
                    } else {
                        self.monitor_column(ui, editable, dirty)
                    }
                });
            });
        }

        self.picker_window(ctx);
        self.manufacturer_windows(ctx);
        self.save_to_library_window(ctx);
        self.library_window_ui(ctx);
        self.jingle_window(ctx);
        self.confirm_window(ctx);
    }
}

/// The widest a pop-up window may be: `max` on a desktop, never wider than a phone screen.
fn window_width(ctx: &egui::Context, max: f32) -> f32 {
    (ctx.screen_rect().width() - 32.0).clamp(220.0, max)
}

/// "PC" on the desktop, "phone" on Android, for the warnings that say not to let it sleep.
const THIS_DEVICE: &str = if cfg!(target_os = "android") { "phone" } else { "PC" };

/// Below this width (a phone) the two columns are stacked into one.
const NARROW_WIDTH: f32 = 700.0;

fn is_narrow(ctx: &egui::Context) -> bool {
    ctx.screen_rect().width() < NARROW_WIDTH
}

/// A slider with its value. On the desktop the slider's own value box is used; on a phone the value is a separate box that
/// opens the keyboard dialog when tapped (the slider's own box cannot be typed into there).
fn slider_with_value(ui: &mut egui::Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, decimals: usize, suffix: &str, title: &str) -> bool {
    #[cfg(not(target_os = "android"))]
    {
        let _ = title;
        ui.add(egui::Slider::new(value, range).fixed_decimals(decimals).suffix(suffix)).changed()
    }
    #[cfg(target_os = "android")]
    {
        let before = *value;
        ui.horizontal(|ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - 110.0).max(80.0);
            ui.add(egui::Slider::new(value, range.clone()).show_value(false));
            let r = ui.add(egui::DragValue::new(value).range(range.clone()).fixed_decimals(decimals).suffix(suffix));
            touch::tap_number(&r, value, *range.start() as f64, *range.end() as f64, title);
        });
        *value != before
    }
}

/// `[ value ] [-] [+]`: a number you can drag or type, with single-step buttons.
fn step_value(ui: &mut egui::Ui, value: &mut f32, min: f32, max: f32, signed: bool) {
    ui.horizontal(|ui| {
        let mut drag = egui::DragValue::new(value).range(min..=max).speed(touch::drag_speed(1.0)).fixed_decimals(0);
        if signed {
            drag = drag.custom_formatter(|v, _| format!("{v:+.0}")).custom_parser(|s| s.trim().parse::<f64>().ok());
        }
        let r = ui.add(drag);
        touch::tap_number(&r, value, min as f64, max as f64, "Value");
        if ui.small_button("-").clicked() {
            *value = (*value - 1.0).max(min);
        }
        if ui.small_button("+").clicked() {
            *value = (*value + 1.0).min(max);
        }
    });
}

/// The app icon for the window and the taskbar (the same picture as the Android and macOS app icons).
#[cfg(not(target_os = "android"))]
fn window_icon() -> egui::IconData {
    let png = include_bytes!("../../../assets/icon/icon-256.png");
    match image::load_from_memory(png) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            egui::IconData { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }
        }
        Err(_) => egui::IconData::default(),
    }
}

/// The desktop program (Windows, Linux, macOS).
#[cfg(not(target_os = "android"))]
pub fn run_desktop() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([720.0, 690.0]).with_min_inner_size([680.0, 480.0]).with_title("Axon Programmer").with_icon(window_icon()),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "Axon Programmer",
        options,
        Box::new(|cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(App::new(&cc.egui_ctx)))
        }),
    )
}

/// The Android entry point: `AxonActivity` (a NativeActivity) loads this library and calls it.
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("AxonProgrammer"));
    let options = eframe::NativeOptions { android_app: Some(app), ..Default::default() };
    let result = eframe::run_native(
        "Axon Programmer",
        options,
        Box::new(|cc| {
            theme::apply(&cc.egui_ctx);
            theme::touch_sizes(&cc.egui_ctx);
            Ok(Box::new(App::new(&cc.egui_ctx)))
        }),
    );
    if let Err(e) = result {
        log::error!("The app stopped: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;
    use std::{cell::RefCell, rc::Rc, time::Duration};

    /// `Harness::run` stops once a frame asks for no repaint, and fails after this many frames. The default is 4, which is
    /// too few here: egui needs about 3 frames to settle after a click, and the simulated worker thread also asks for a
    /// repaint whenever it sends an event (every ~120 ms), so a busy machine pushed the count over the limit now and then.
    const HARNESS_MAX_STEPS: u64 = 30;

    /// Runs the whole real window against the simulated programmer until the servo's settings have been read.
    fn connected_window() -> (Harness<'static>, Rc<RefCell<Option<App>>>) {
        connected_window_with(None)
    }

    /// Like `connected_window`, with a settings library in a throwaway folder (so a test never touches the real one).
    fn connected_window_with(library: Option<Library>) -> (Harness<'static>, Rc<RefCell<Option<App>>>) {
        connected_window_sized(egui::vec2(720.0, 640.0), library)
    }

    fn connected_window_sized(size: egui::Vec2, library: Option<Library>) -> (Harness<'static>, Rc<RefCell<Option<App>>>) {
        let mut library = library;
        let app: Rc<RefCell<Option<App>>> = Rc::new(RefCell::new(None));
        let shared = app.clone();
        let mut harness = Harness::builder().with_size(size).with_max_steps(HARNESS_MAX_STEPS).build(move |ctx| {
            let mut slot = shared.borrow_mut();
            let app = slot.get_or_insert_with(|| {
                theme::apply(ctx);
                let mut a = App::with_library(ctx, library.take());
                a.simulator = true; // the user ticks Simulator: it is off when the app opens
                a.send(Cmd::Connect { simulator: true, sim_v1: false });
                a
            });
            app.ui(ctx);
        });
        for _ in 0..400 {
            harness.step();
            if app.borrow().as_ref().is_some_and(|a| a.block.is_some()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(app.borrow().as_ref().is_some_and(|a| a.block.is_some()), "the simulated servo was never read");
        (harness, app)
    }

    /// A v1 programmer: the window shows the v1 panel, Write sends only Sensitivity and Soft Start, and reading back
    /// shows them; v2-only actions are off.
    #[test]
    fn a_v1_servo_is_read_edited_and_written() {
        use axon_core::v1::V1Sensitivity;
        let app: Rc<RefCell<Option<App>>> = Rc::new(RefCell::new(None));
        let shared = app.clone();
        let mut harness = Harness::builder().with_size(egui::vec2(720.0, 640.0)).with_max_steps(HARNESS_MAX_STEPS).build(move |ctx| {
            let mut slot = shared.borrow_mut();
            let app = slot.get_or_insert_with(|| {
                theme::apply(ctx);
                let mut a = App::with_library(ctx, None);
                a.simulator = true;
                a.sim_v1 = true;
                a.send(Cmd::Connect { simulator: true, sim_v1: true });
                a
            });
            app.ui(ctx);
        });
        let wait = |harness: &mut Harness, done: &dyn Fn(&App) -> bool| {
            for _ in 0..400 {
                harness.step();
                if app.borrow().as_ref().is_some_and(|a| done(a)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("timed out");
        };
        wait(&mut harness, &|a| a.v1.block.is_some());
        {
            let guard = app.borrow();
            let a = guard.as_ref().unwrap();
            assert!(a.is_v1());
            assert_eq!(a.model, "SA81BHMW");
            let e = a.v1.edits.unwrap();
            assert_eq!(e.sensitivity, V1Sensitivity::UltraHigh);
            assert!(!e.soft_start);
            assert_eq!((e.range, e.damping, e.max_power), (250, 80, 255));
        }
        harness.run();
        assert!(harness.query_by_label("Middle position").is_some(), "the v1 panel is shown");
        {
            let mut guard = app.borrow_mut();
            let a = guard.as_mut().unwrap();
            let e = a.v1.edits.as_mut().unwrap();
            e.sensitivity = V1Sensitivity::High;
            e.soft_start = true;
        }
        harness.run();
        harness.get_by_label("Write (2)").click();
        wait(&mut harness, &|a| a.v1.base.is_some_and(|b| b.soft_start && b.sensitivity == V1Sensitivity::High));
        let guard = app.borrow();
        let a = guard.as_ref().unwrap();
        let b = a.v1.block.as_ref().unwrap();
        assert_eq!(b.bytes()[0x0C], 0x20);
        assert_eq!(b.bytes()[0x25], 0x91);
        assert_eq!(a.v1.changes(), 0, "after the write the window shows what the servo holds");
    }

    /// Pressing the programmer's joystick while it has control hands control to the laptop by itself; the window sees
    /// it in the telemetry and unlocks position control without sending anything. A second press takes it back.
    #[test]
    fn a_joystick_press_that_hands_control_to_the_laptop_unlocks_position_control() {
        let (mut harness, app) = connected_window();
        let wait = |harness: &mut Harness, want: bool| {
            for _ in 0..200 {
                harness.step();
                if app.borrow().as_ref().is_some_and(|a| a.position_enabled == want) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("position control never became {want}");
        };
        assert!(!app.borrow().as_ref().unwrap().position_enabled, "joystick has control at start");
        app.borrow().as_ref().unwrap().send(Cmd::SimPressJoystick);
        wait(&mut harness, true);
        {
            let guard = app.borrow();
            let a = guard.as_ref().unwrap();
            assert!(a.log.iter().any(|l| l.contains("handed control to the laptop")));
            assert_eq!(a.pulse, 1500.0, "the slider starts at the output, so nothing jumps");
        }
        app.borrow().as_ref().unwrap().send(Cmd::SimPressJoystick);
        wait(&mut harness, false);
    }

    /// The programmer's joystick set a new zero: the window reads the servo again, shows the new center, and keeps
    /// other edits the user has not written yet.
    #[test]
    fn a_zero_set_with_the_joystick_is_read_and_shown() {
        let (mut harness, app) = connected_window();
        let old = app.borrow().as_ref().unwrap().s.neutral;
        let damping = {
            let mut guard = app.borrow_mut();
            let a = guard.as_mut().unwrap();
            a.s.damping += 1.0; // an unwritten edit that must survive
            a.s.damping
        };
        app.borrow().as_ref().unwrap().send(Cmd::SimSetZero(23));
        for _ in 0..300 {
            harness.step();
            if app.borrow().as_ref().is_some_and(|a| a.base.as_ref().is_some_and(|b| b.neutral == 23.0)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let guard = app.borrow();
        let a = guard.as_ref().unwrap();
        assert_ne!(old, 23.0);
        assert_eq!(a.base.as_ref().unwrap().neutral, 23.0, "the servo's new center was read");
        assert_eq!(a.s.neutral, 23.0, "and shown");
        assert_eq!(a.s.damping, damping, "other unwritten edits stay");
        assert_eq!(a.block.as_ref().unwrap().neutral(), 23);
        assert!(a.control_text.contains("zero set"), "{}", a.control_text);
        assert!(a.log.iter().any(|l| l.contains("center offset is now +23")), "{:?}", a.log);
        assert!(a.zero_refresh.is_none());
    }

    /// At the default window width the toolbar must not wrap onto a second row.
    #[test]
    fn toolbar_fits_on_one_row_at_the_default_width() {
        let (harness, _app) = connected_window();
        let top = |label: &str| harness.get_by_label(label).raw_bounds().expect("button has bounds").y0;
        let first = top("Disconnect");
        for label in ["Read", "Write", "Revert", "Flash...", "Recover..."] {
            assert!((top(label) - first).abs() < 2.0, "{label} wrapped onto another row");
        }
    }

    /// The appearance choice lives in the menu bar, on the same row as File, not in the toolbar below it.
    #[test]
    fn the_ui_menu_sits_in_the_menu_bar_next_to_file() {
        let (harness, _app) = connected_window();
        let top = |label: &str| harness.get_by_label(label).raw_bounds().expect("has bounds").y0;
        assert!((top("UI") - top("File")).abs() < 2.0, "UI is not on the same row as File");
        assert!(top("UI") + 10.0 < top("Disconnect"), "UI should be above the toolbar buttons");
    }

    /// The logo is on the menu row, at the right-hand end, and does not overlap any menu.
    #[test]
    fn the_logo_sits_at_the_end_of_the_menu_bar_out_of_the_way() {
        let (harness, _app) = connected_window();
        let logo = harness.get_by_label("Quantum Robotics logo").raw_bounds().expect("logo has bounds");
        let file = harness.get_by_label("File").raw_bounds().expect("File has bounds");
        let ui_menu = harness.get_by_label("UI").raw_bounds().expect("UI has bounds");
        let toolbar = harness.get_by_label("Disconnect").raw_bounds().expect("toolbar has bounds");
        assert!((logo.y0 - file.y0).abs() < 8.0 && logo.y1 < toolbar.y0, "logo is not on the menu row");
        assert!(logo.x0 > ui_menu.x1 + 50.0, "logo overlaps the menus");
        assert!(logo.x1 > 720.0 - 40.0, "logo is not at the right-hand end");
        assert!(logo.y1 - logo.y0 <= 22.0, "logo is too tall for the menu bar");
    }

    /// A normal flash offers only the built-in firmware that fits the connected servo (the simulated one is a MAXMK2).
    #[test]
    fn flash_offers_only_the_firmware_for_the_connected_servo() {
        let (mut harness, app) = connected_window();
        harness.get_by_label("Flash...").click();
        harness.run();
        assert!(app.borrow().as_ref().unwrap().picker.is_some(), "the picker did not open");
        assert!(harness.query_by_label_contains("Built-in firmware for MAXMK2").is_some());
        assert!(harness.query_by_label_contains("Servo Mode   (tag ASSV32 07/07/25)").is_some());
        assert!(harness.query_by_label_contains("CR Mode   (tag ASSV34 08/06/25)").is_some());
        assert!(harness.query_by_label_contains("MINI").is_none(), "MINI firmware must not be offered for a MAX servo");
        assert!(harness.get_by_label("Continue").is_disabled(), "nothing is chosen yet, so Continue must be disabled");
    }

    /// A v1 servo gets the same picker as a v2 one: the built-in Servo Mode / CR Mode firmware for its model (here the
    /// simulated Max, `SA81BHMW`), never the Mini or an MK2 image; the whole flash runs to Done.
    #[test]
    fn a_v1_servo_is_offered_its_built_in_firmware_and_flashes_it() {
        let app: Rc<RefCell<Option<App>>> = Rc::new(RefCell::new(None));
        let shared = app.clone();
        let mut harness = Harness::builder().with_size(egui::vec2(720.0, 640.0)).with_max_steps(HARNESS_MAX_STEPS).build(move |ctx| {
            let mut slot = shared.borrow_mut();
            let app = slot.get_or_insert_with(|| {
                theme::apply(ctx);
                let mut a = App::with_library(ctx, None);
                a.simulator = true;
                a.sim_v1 = true;
                a.send(Cmd::Connect { simulator: true, sim_v1: true });
                a
            });
            app.ui(ctx);
        });
        for _ in 0..400 {
            harness.step();
            if app.borrow().as_ref().is_some_and(|a| a.v1.block.is_some()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(app.borrow().as_ref().is_some_and(|a| a.v1.block.is_some()), "the simulated v1 servo was never read");
        harness.run();
        harness.get_by_label("Flash...").click();
        harness.run();
        assert!(harness.query_by_label_contains("Axon Max (v1)").is_none(), "the radio list shows the mode, the model is in the heading");
        assert!(harness.query_by_label_contains("Built-in firmware for SA81BHMW").is_some());
        assert!(harness.query_by_label_contains("CR Mode").is_some() && harness.query_by_label_contains("Servo Mode").is_some());
        assert!(harness.query_by_label_contains("MINI").is_none() && harness.query_by_label_contains("MAX MK2").is_none());
        harness.get_by_label_contains("Servo Mode").click();
        harness.run();
        harness.get_by_label("Continue").click();
        harness.run();
        assert!(harness.query_by_label_contains("Built-in firmware: Axon Max (v1), Servo Mode").is_some(), "the confirmation does not name the firmware");
        harness.get_by_label("Flash").click();
        let mut phase = String::new();
        for _ in 0..3000 {
            harness.step();
            phase = app.borrow().as_ref().unwrap().flash_phase.clone();
            if phase == "Done" || phase == "Failed" {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let status = app.borrow().as_ref().unwrap().status.clone();
        assert_eq!(phase, "Done", "status: {status}");
    }

    /// Recover cannot read the servo's model, so it offers every built-in firmware and says so.
    #[test]
    fn recover_offers_all_built_in_firmware() {
        let (mut harness, _app) = connected_window();
        harness.get_by_label("Recover...").click();
        harness.run();
        assert!(harness.query_by_label_contains("cannot be read").is_some());
        for title in ["MAX MK2, Servo Mode", "MAX MK2, CR Mode", "MINI MK2, Servo Mode", "MINI MK2, CR Mode"] {
            assert!(harness.query_by_label_contains(title).is_some(), "{title} is not offered");
        }
    }

    /// Cancel closes the picker and changes nothing.
    #[test]
    fn cancelling_the_picker_changes_nothing() {
        let (mut harness, app) = connected_window();
        harness.get_by_label("Flash...").click();
        harness.run();
        harness.get_by_label("Cancel").click();
        harness.run();
        let app = app.borrow();
        let app = app.as_ref().unwrap();
        assert!(app.picker.is_none() && app.confirm.is_none() && !app.flashing);
    }

    /// The whole path: pick a built-in firmware, read the confirmation, flash it to the simulated servo until Done.
    #[test]
    fn a_built_in_firmware_flashes_to_the_simulated_servo() {
        let (mut harness, app) = connected_window();
        harness.get_by_label("Flash...").click();
        harness.run();
        harness.get_by_label_contains("Servo Mode").click();
        harness.run();
        harness.get_by_label("Continue").click();
        harness.run();
        assert!(app.borrow().as_ref().unwrap().picker.is_none());
        assert!(harness.query_by_label_contains("Built-in firmware: MAX MK2, Servo Mode, tag ASSV32 07/07/25").is_some(), "the confirmation does not name the firmware");
        assert!(!app.borrow().as_ref().unwrap().flashing, "nothing may flash before the user confirms");

        harness.get_by_label("Flash").click();
        let mut phase = String::new();
        for _ in 0..3000 {
            harness.step();
            phase = app.borrow().as_ref().unwrap().flash_phase.clone();
            if phase == "Done" || phase == "Failed" {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let status = app.borrow().as_ref().unwrap().status.clone();
        assert_eq!(phase, "Done", "the flash did not finish: {status}");
    }

    fn click_menu(harness: &mut Harness<'static>, menu: &str, item: &str) {
        harness.get_by_label(menu).click();
        harness.run();
        harness.get_by_label(item).click();
        harness.run();
    }

    fn manufacturer_box_visible(harness: &Harness<'static>) -> bool {
        harness.query_by_label("Help: Manufacturer settings").is_some()
    }

    /// Steps until `done` is true (the simulated servo answers from a background thread).
    fn wait_until(harness: &mut Harness<'static>, app: &Rc<RefCell<Option<App>>>, what: &str, done: impl Fn(&App) -> bool) {
        for _ in 0..3000 {
            harness.step();
            if done(app.borrow().as_ref().unwrap()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for: {what}");
    }

    /// The simulator is off when the app opens: the box is unticked, there is no Simulator menu, nothing is connected.
    #[test]
    fn the_simulator_is_off_when_the_app_opens() {
        let app: Rc<RefCell<Option<App>>> = Rc::new(RefCell::new(None));
        let shared = app.clone();
        let mut harness = Harness::builder().with_size(egui::vec2(720.0, 640.0)).with_max_steps(HARNESS_MAX_STEPS).build(move |ctx| {
            let mut slot = shared.borrow_mut();
            let app = slot.get_or_insert_with(|| {
                theme::apply(ctx);
                App::with_library(ctx, None)
            });
            app.ui(ctx);
        });
        harness.run();
        assert!(!app.borrow().as_ref().unwrap().simulator, "Simulator must be unticked at startup");
        assert!(harness.query_by_label("Simulator").is_none(), "the Simulator menu should only exist once the box is ticked");
        assert!(harness.query_by_label_contains("Programmer: not connected").is_some());
    }

    /// File, Servo, Manufacturer, Simulator, UI, left to right.
    #[test]
    fn the_manufacturer_menu_sits_between_servo_and_simulator() {
        let (harness, _app) = connected_window();
        let x = |label: &str| harness.get_by_label(label).raw_bounds().expect("has bounds").x0;
        assert!(x("File") < x("Servo") && x("Servo") < x("Manufacturer") && x("Manufacturer") < x("Simulator") && x("Simulator") < x("UI"));
    }

    /// Locked at the start. The first warning is professional and says what matters (untested, unknown, can fry the
    /// servo); cancelling at any warning leaves it locked; only the third warning's button unlocks it.
    #[test]
    fn manufacturer_settings_need_all_three_warnings() {
        let (mut harness, app) = connected_window();
        assert!(!manufacturer_box_visible(&harness), "must be hidden at the start");

        click_menu(&mut harness, "Manufacturer", "Unlock manufacturer settings...");
        for words in ["untested", "We do not know what they do", "permanently damage"] {
            assert!(harness.query_by_label_contains(words).is_some(), "warning 1 must say: {words}");
        }
        harness.get_by_label("Cancel").click();
        harness.run();
        assert!(!manufacturer_box_visible(&harness) && app.borrow().as_ref().unwrap().mfg.warning.is_none());

        click_menu(&mut harness, "Manufacturer", "Unlock manufacturer settings...");
        harness.get_by_label("I understand, continue").click();
        harness.run();
        assert!(harness.query_by_label_contains("Still here? Bold.").is_some(), "warning 2 did not appear");
        harness.get_by_label("Take me back").click();
        harness.run();
        assert!(!manufacturer_box_visible(&harness) && !app.borrow().as_ref().unwrap().mfg.unlocked, "backing out at warning 2 must stay locked");

        click_menu(&mut harness, "Manufacturer", "Unlock manufacturer settings...");
        harness.get_by_label("I understand, continue").click();
        harness.run();
        harness.get_by_label("I like living dangerously").click();
        harness.run();
        assert!(harness.query_by_label_contains("FINAL WARNING").is_some(), "warning 3 did not appear");
        assert!(!app.borrow().as_ref().unwrap().mfg.unlocked, "still locked until the last button");
        harness.get_by_label("Unlock manufacturer settings").click();
        harness.run();
        assert!(app.borrow().as_ref().unwrap().mfg.unlocked);
        assert!(manufacturer_box_visible(&harness), "the Manufacturer settings box should appear once unlocked");
    }

    /// Manufacturer values are only written after one more question, only the changed one is sent, and cancelling sends nothing.
    #[test]
    fn manufacturer_values_need_one_more_confirmation_before_they_are_written() {
        let (mut harness, app) = connected_window();
        let before = app.borrow().as_ref().unwrap().block.clone().unwrap();
        let (old_min, old_amp) = (before.min_power(), before.sys_amp());
        let new_min = if old_min < 255 { old_min + 1 } else { old_min - 1 };
        {
            let mut guard = app.borrow_mut();
            let a = guard.as_mut().unwrap();
            a.mfg.unlocked = true;
            a.mfg.min_power = new_min;
            // saving a settings file never carries the unwritten manufacturer edit; Write does
            assert_eq!(a.edited_block().unwrap().min_power(), old_min);
            assert_eq!(a.block_to_write().unwrap().min_power(), new_min);
        }
        harness.run();
        harness.get_by_label("Write (1)").click();
        harness.run();
        assert!(app.borrow().as_ref().unwrap().mfg_write.is_some(), "the extra question did not appear");
        assert!(harness.query_by_label_contains(&format!("MinPower: {old_min} -> {new_min}")).is_some(), "the question must name the value");
        assert!(harness.query_by_label_contains("They are untested here and their meaning is unknown").is_some(), "the question must repeat the warning");

        // Cancel: nothing is sent, the edit stays
        harness.get_by_label("Cancel").click();
        harness.run();
        for _ in 0..30 {
            harness.step();
            std::thread::sleep(Duration::from_millis(10));
        }
        {
            let guard = app.borrow();
            let a = guard.as_ref().unwrap();
            assert!(a.mfg_write.is_none());
            assert_eq!(a.block.as_ref().unwrap().min_power(), old_min, "cancelling must not write");
            assert_eq!(a.mfg.min_power, new_min, "the edit stays in the window");
        }

        // Confirm: written, and only that byte changed
        harness.get_by_label("Write (1)").click();
        harness.run();
        harness.get_by_label("Write").click();
        wait_until(&mut harness, &app, "the servo to hold the new MinPower", |a| a.block.as_ref().is_some_and(|b| b.min_power() == new_min));
        let guard = app.borrow();
        let a = guard.as_ref().unwrap();
        assert_eq!(a.block.as_ref().unwrap().sys_amp(), old_amp, "an unchanged manufacturer value must not be sent");
        assert_eq!(a.mfg.count(), 0, "after the write nothing is pending");
    }

    /// An ordinary Write does not ask the manufacturer question and leaves both manufacturer bytes alone, even when unlocked.
    #[test]
    fn an_ordinary_write_leaves_the_manufacturer_values_alone() {
        let (mut harness, app) = connected_window();
        let before = app.borrow().as_ref().unwrap().block.clone().unwrap();
        let new_damping = if before.damping() < 250 { before.damping() + 5 } else { before.damping() - 5 };
        {
            let mut guard = app.borrow_mut();
            let a = guard.as_mut().unwrap();
            a.mfg.unlocked = true; // unlocked, but no manufacturer value was edited
            a.s.damping = new_damping as f32;
        }
        harness.run();
        harness.get_by_label("Write (1)").click();
        harness.run();
        assert!(app.borrow().as_ref().unwrap().mfg_write.is_none(), "no manufacturer question when no manufacturer value changed");
        wait_until(&mut harness, &app, "the servo to hold the new damping", |a| a.block.as_ref().is_some_and(|b| b.damping() == new_damping));
        let guard = app.borrow();
        let b = guard.as_ref().unwrap().block.as_ref().unwrap();
        assert_eq!((b.min_power(), b.sys_amp()), (before.min_power(), before.sys_amp()));
    }

    /// Locking again throws away manufacturer edits that were not written, so nothing stays pending out of sight.
    #[test]
    fn locking_again_discards_unwritten_manufacturer_edits() {
        let (mut harness, app) = connected_window();
        let old_min = app.borrow().as_ref().unwrap().block.as_ref().unwrap().min_power();
        {
            let mut guard = app.borrow_mut();
            let a = guard.as_mut().unwrap();
            a.mfg.unlocked = true;
            a.mfg.min_power = if old_min < 255 { old_min + 1 } else { old_min - 1 };
        }
        harness.run();
        assert!(!harness.get_by_label("Write (1)").is_disabled());
        click_menu(&mut harness, "Manufacturer", "Lock manufacturer settings");
        let guard = app.borrow();
        let a = guard.as_ref().unwrap();
        assert!(!a.mfg.unlocked && a.mfg.min_power == old_min && a.mfg.count() == 0 && !a.has_changes());
        assert!(!manufacturer_box_visible(&harness));
        assert!(harness.get_by_label("Write").is_disabled(), "nothing to write after locking");
    }

    /// A folder in the system temp dir for one test's library, removed when the test ends.
    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_library(tag: &str) -> (Library, TempDir) {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("axon-gui-test-{tag}-{}-{nanos}", std::process::id()));
        (Library::new(dir.join("library")), TempDir(dir))
    }

    fn entry_names(app: &Rc<RefCell<Option<App>>>) -> Vec<String> {
        app.borrow().as_ref().unwrap().library.as_ref().unwrap().list().into_iter().map(|e| e.name).collect()
    }

    /// The servo's current settings as a settings file (what Save settings to library stores).
    fn current_settings(a: &App) -> SettingsFile {
        SettingsFile { model: a.model.clone(), firmware: a.firmware.clone(), block: a.edited_block().unwrap() }
    }

    /// Saving settings needs no file dialog: pick a name (suggested), Save, and it is in the library.
    #[test]
    fn saving_to_the_library_needs_no_file_dialog() {
        let (library, _dir) = temp_library("save");
        let (mut harness, app) = connected_window_with(Some(library));
        click_menu(&mut harness, "File", "Save settings to library...");
        assert_eq!(app.borrow().as_ref().unwrap().save_to_library.as_ref().unwrap().name, "MAXMK2", "the model's name is suggested");
        harness.get_by_label("Save").click();
        harness.run();
        assert!(app.borrow().as_ref().unwrap().save_to_library.is_none());
        assert_eq!(entry_names(&app), ["MAXMK2"]);
        assert!(app.borrow().as_ref().unwrap().status.contains("Saved the settings to the library as \"MAXMK2\""));
    }

    /// A taken name is refused with a clear message and the dialog stays open; the next suggestion is unique.
    #[test]
    fn a_name_already_in_the_library_is_refused() {
        let (library, _dir) = temp_library("duplicate");
        let (mut harness, app) = connected_window_with(Some(library));
        click_menu(&mut harness, "File", "Save settings to library...");
        harness.get_by_label("Save").click();
        harness.run();

        click_menu(&mut harness, "File", "Save settings to library...");
        assert_eq!(app.borrow().as_ref().unwrap().save_to_library.as_ref().unwrap().name, "MAXMK2 2", "a taken name is never suggested");
        app.borrow_mut().as_mut().unwrap().save_to_library.as_mut().unwrap().name = "maxmk2".into();
        harness.run();
        harness.get_by_label("Save").click();
        harness.run();
        assert!(harness.query_by_label_contains("There is already a saved setting called").is_some());
        assert!(app.borrow().as_ref().unwrap().save_to_library.is_some(), "the dialog stays open to fix the name");
        assert_eq!(entry_names(&app), ["MAXMK2"]);
        harness.get_by_label("Cancel").click();
        harness.run();
        assert!(app.borrow().as_ref().unwrap().save_to_library.is_none());
    }

    /// Open the library, select an entry, then Load, Rename and Delete it.
    #[test]
    fn the_library_lists_loads_renames_and_deletes() {
        let (library, _dir) = temp_library("window");
        let (mut harness, app) = connected_window_with(Some(library));
        let (saved_damping, servo_block) = {
            let guard = app.borrow();
            let a = guard.as_ref().unwrap();
            a.library.as_ref().unwrap().save("Racing", &current_settings(a)).unwrap();
            (a.s.damping, a.block.clone().unwrap())
        };
        app.borrow_mut().as_mut().unwrap().s.damping = saved_damping + 9.0; // change a setting after saving

        // list, and nothing happens without a selection
        click_menu(&mut harness, "File", "Settings library...");
        assert!(harness.query_by_label_contains("Racing   (MAXMK2, firmware").is_some(), "the entry is not listed");
        for button in ["Load", "Rename...", "Export...", "Delete..."] {
            assert!(harness.get_by_label(button).is_disabled(), "{button} needs a selected entry");
        }

        // Load puts the saved values in the window and sends nothing
        harness.get_by_label_contains("Racing   (MAXMK2").click();
        harness.run();
        harness.get_by_label("Load").click();
        harness.run();
        {
            let guard = app.borrow();
            let a = guard.as_ref().unwrap();
            assert!(a.library_window.is_none(), "Load closes the library");
            assert_eq!(a.s.damping, saved_damping);
            assert!(a.status.contains("Loaded \"Racing\" from the library"), "{}", a.status);
            assert_eq!(a.block.as_ref().unwrap(), &servo_block, "loading must not write to the servo");
        }

        // Rename: a bad name is refused and keeps the field open, a good one renames
        click_menu(&mut harness, "File", "Settings library...");
        harness.get_by_label_contains("Racing   (MAXMK2").click();
        harness.run();
        harness.get_by_label("Rename...").click();
        harness.run();
        let set_rename_text = |text: &str| {
            let mut guard = app.borrow_mut();
            let w = guard.as_mut().unwrap().library_window.as_mut().unwrap();
            match &mut w.action {
                LibraryAction::Rename(t) => *t = text.to_string(),
                _ => panic!("not in rename mode"),
            }
        };
        set_rename_text("bad/name");
        harness.run();
        harness.get_by_label("Rename").click();
        harness.run();
        assert!(harness.query_by_label_contains("cannot contain").is_some());
        assert_eq!(entry_names(&app), ["Racing"]);
        set_rename_text("Fast");
        harness.run();
        harness.get_by_label("Rename").click();
        harness.run();
        assert_eq!(entry_names(&app), ["Fast"]);
        assert!(harness.query_by_label_contains("Renamed to \"Fast\"").is_some());

        // Delete: asks first; Cancel keeps it; Delete removes it
        harness.get_by_label("Delete...").click();
        harness.run();
        assert!(harness.query_by_label_contains("This cannot be undone").is_some());
        harness.get_by_label("Cancel").click();
        harness.run();
        assert_eq!(entry_names(&app), ["Fast"], "cancelling keeps the entry");
        harness.get_by_label("Delete...").click();
        harness.run();
        harness.get_by_label("Delete").click();
        harness.run();
        assert!(entry_names(&app).is_empty());
        assert!(harness.query_by_label_contains("The library is empty").is_some());
        harness.get_by_label("Close").click();
        harness.run();
        assert!(app.borrow().as_ref().unwrap().library_window.is_none());
    }

    /// Settings from the library never carry MinPower / SysAmp into the window, even when those were unlocked.
    #[test]
    fn loading_from_the_library_never_changes_the_manufacturer_values() {
        let (library, _dir) = temp_library("mfg");
        let (mut harness, app) = connected_window_with(Some(library));
        let old_min = {
            let guard = app.borrow();
            let a = guard.as_ref().unwrap();
            let old_min = a.block.as_ref().unwrap().min_power();
            let mut other = current_settings(a);
            other.block.set_min_power(if old_min < 255 { old_min + 1 } else { old_min - 1 });
            a.library.as_ref().unwrap().save("OtherServo", &other).unwrap();
            old_min
        };
        app.borrow_mut().as_mut().unwrap().mfg.unlocked = true;
        click_menu(&mut harness, "File", "Settings library...");
        harness.get_by_label_contains("OtherServo   (MAXMK2").click();
        harness.run();
        harness.get_by_label("Load").click();
        harness.run();
        let guard = app.borrow();
        let a = guard.as_ref().unwrap();
        assert!(a.status.starts_with("Loaded"), "{}", a.status);
        assert_eq!(a.mfg.min_power, old_min, "the manufacturer value in the window is the servo's, not the entry's");
        assert_eq!(a.block_to_write().unwrap().min_power(), old_min);
        assert_eq!(a.mfg.count(), 0);
    }

    #[test]
    fn every_help_icon_shows_its_text_in_the_real_window() {
        let (mut harness, _app) = connected_window();
        for (title, words) in [
            ("Settings", "marks a setting you changed"),
            ("Over load protection", "double-click it to type one"),
            ("Travel", "Drag the round handles"),
            ("Position control", "Take control hands the servo"),
            ("Current indication", "The bar shows the current"),
        ] {
            assert!(harness.query_by_label_contains(words).is_none(), "{title}: text visible before hovering");
            harness.get_by_label(&format!("Help: {title}")).hover();
            for _ in 0..12 {
                harness.step();
            }
            assert!(harness.query_by_label_contains(words).is_some(), "{title}: the ? did not show its text on hover");
        }
    }
    // ---- the custom startup jingle ----------------------------------------------------------------------

    fn stock_image(file: &str) -> SfmFile {
        STOCK_FIRMWARE.iter().find(|f| f.file_name == file).unwrap().load().unwrap()
    }

    /// With patching off the image is exactly the one chosen; with it on, a Servo Mode image carries the jingle.
    #[test]
    fn the_jingle_is_patched_into_a_flash_only_when_enabled() {
        let (_harness, app) = connected_window();
        let mut slot = app.borrow_mut();
        let app = slot.as_mut().unwrap();
        let image = stock_image("Axon_MAX_MK2_Servo_Mode.sfm");

        app.confirm_flash(image.clone(), "test".into(), false);
        assert_eq!(app.confirm.take().unwrap().image.to_bytes(), image.to_bytes(), "off: the image must be untouched");

        app.jingle.enabled = true;
        app.confirm_flash(image.clone(), "test".into(), false);
        let c = app.confirm.take().unwrap();
        assert_ne!(c.image.to_bytes(), image.to_bytes());
        assert!(c.message.contains("Custom startup jingle patched in: Startup"), "{}", c.message);

        // CR Mode is not supported: flashed as it is, and the window says so
        let cr = stock_image("Axon_MAX_MK2_CR_Mode.sfm");
        app.confirm_flash(cr.clone(), "test".into(), false);
        let c = app.confirm.take().unwrap();
        assert_eq!(c.image.to_bytes(), cr.to_bytes());
        assert!(c.message.contains("No custom jingle added"), "{}", c.message);

        // Recover is never patched (the box comes after the bootloader check, so build it directly)
        app.build_confirm(image.clone(), "test".into(), true, String::new());
        assert_eq!(app.confirm.take().unwrap().image.to_bytes(), image.to_bytes());
    }

    /// Recover checks the bootloader first: no confirmation box until the check has answered, and the result is named
    /// in the box.
    #[test]
    fn recover_checks_the_bootloader_before_the_confirmation_box() {
        let (_harness, app) = connected_window();
        let mut slot = app.borrow_mut();
        let app = slot.as_mut().unwrap();
        let image = stock_image("Axon_MAX_MK2_Servo_Mode.sfm");
        app.confirm_flash(image.clone(), "test".into(), true);
        assert!(app.confirm.is_none(), "the box must wait for the check");
        assert!(app.status.contains("Checking the bootloader"), "{}", app.status);
        app.build_confirm(image, "test".into(), true, "Bootloader check passed: V0.3 / 0822.".into());
        let c = app.confirm.take().unwrap();
        assert!(c.message.contains("Bootloader check passed: V0.3 / 0822."), "{}", c.message);
        assert_eq!(c.button, "Recover");
    }

    /// A jingle that breaks the limits is refused rather than silently dropped.
    #[test]
    fn an_invalid_jingle_stops_the_flash() {
        let (_harness, app) = connected_window();
        let mut slot = app.borrow_mut();
        let app = slot.as_mut().unwrap();
        app.jingle.enabled = true;
        app.jingle.rtttl = "nonsense".into();
        app.confirm_flash(stock_image("Axon_MAX_MK2_Servo_Mode.sfm"), "test".into(), false);
        assert!(app.confirm.is_none());
        assert!(app.status.contains("nothing was changed"), "{}", app.status);
    }

    /// The editor opens, shows the steps, and Save stores the choice in the jingle file.
    #[test]
    fn the_jingle_editor_saves_to_the_jingle_file() {
        let dir = std::env::temp_dir().join(format!("axon-jingle-test-{}", std::process::id()));
        let (mut harness, app) = connected_window();
        {
            let mut slot = app.borrow_mut();
            let a = slot.as_mut().unwrap();
            a.jingle_path = Some(dir.join("jingle.txt"));
            a.jingle_editor = Some(jingle_ui::Editor::new(JinglePrefs { enabled: true, ..JinglePrefs::default() }));
        }
        harness.run();
        assert!(harness.query_by_label("Startup jingle").is_some());
        assert!(harness.query_by_label_contains("motor driven").is_some());
        harness.get_by_label("Save").click();
        harness.run();
        let text = std::fs::read_to_string(dir.join("jingle.txt")).expect("the jingle file was not written");
        assert!(text.contains("enabled=1") && text.contains("rtttl=Startup:b=214,o=6,d=16:g,c7,e7,8g7."), "{text}");
        assert!(app.borrow().as_ref().unwrap().jingle_editor.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cancelling_the_jingle_editor_changes_nothing() {
        let (mut harness, app) = connected_window();
        app.borrow_mut().as_mut().unwrap().jingle_editor = Some(jingle_ui::Editor::new(JinglePrefs { enabled: true, ..JinglePrefs::default() }));
        harness.run();
        harness.get_by_label("Cancel").click();
        harness.run();
        let slot = app.borrow();
        let a = slot.as_ref().unwrap();
        assert!(a.jingle_editor.is_none() && !a.jingle.enabled);
    }

    /// There is no length limit, but a jingle past what the safety checks covered says so, and can still be saved.
    #[test]
    fn a_very_long_jingle_is_allowed_but_flagged() {
        let (mut harness, app) = connected_window();
        let long = JinglePrefs { enabled: true, rtttl: "Amongus:b=95,o=5,d=4:c4,8c6,8d#6,8f6,8f#6,8f6,8d#6,c6,8c6,16a#,16d6,c6".into(), scale_percent: 100 };
        app.borrow_mut().as_mut().unwrap().jingle_editor = Some(jingle_ui::Editor::new(long));
        harness.run();
        assert!(harness.query_by_label_contains("Longer than the").is_some());
        assert!(!harness.get_by_label("Save").is_disabled());
    }

    /// On a phone-sized window the two columns are stacked into one scrolling column; the logo stays in the menu bar.
    #[test]
    fn a_phone_sized_window_stacks_the_columns() {
        let (harness, _app) = connected_window_sized(egui::vec2(400.0, 800.0), None);
        let x = |label: &str| harness.get_by_label(label).raw_bounds().unwrap_or_else(|| panic!("{label} has no bounds")).x0;
        assert!((x("Sensitivity") - x("Servo")).abs() < 40.0, "settings are not at the left");
        let logo = harness.get_by_label("Quantum Robotics logo").raw_bounds().expect("the logo is in the menu bar on a phone too");
        let ui_menu = harness.get_by_label("UI").raw_bounds().expect("UI menu");
        assert!(logo.x1 <= 400.0 && logo.x0 >= ui_menu.x1, "the logo is cut off or overlaps the menus: {logo:?} vs {ui_menu:?}");
        assert!((logo.y0 - ui_menu.y0).abs() < 12.0, "the logo is not on the menu row");
        // everything is in one column: the settings box spans the window, it does not stop at a side panel
        let settings = harness.get_by_label("Sensitivity").raw_bounds().unwrap();
        assert!(settings.x1 < 400.0 && x("Sensitivity") < 200.0);
    }
}
