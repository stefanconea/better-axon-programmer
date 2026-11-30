// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod gauge;
mod worker;

use std::time::Instant;

use axon_core::pulse;
use axon_core::settings::NEUTRAL_LIMIT;
use axon_core::settings_file::{self, SettingsFile};
use axon_core::telemetry::PeakTracker;
use axon_core::update::SfmFile;
use axon_core::{ConfigBlock, ControlSource, EditableSettings, LoseSignal, Sensitivity, SignalType, Telemetry};
use eframe::egui::{self, Align2, Button, Color32, RichText};
use gauge::{ammeter, range_gauge, GaugeState};
use worker::{Cmd, Event, WorkerHandle};

const ORANGE: Color32 = Color32::from_rgb(0xC7, 0x77, 0x00);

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
        button = egui::Button::new(label).fill(egui::Color32::from_rgb(200, 40, 40));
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
    sim_servo: bool,
    connected: bool,
    servo_present: bool,
    status: String,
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

    // current indication (voltage, current, power: read from the programmer's telemetry)
    tele: Option<Telemetry>,
    peaks: PeakTracker,

    // firmware
    flashing: bool,
    flash_fraction: f32,
    flash_phase: String,
    confirm: Option<Confirm>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self {
            worker: worker::spawn(cc.egui_ctx.clone()),
            started: Instant::now(),
            simulator: true,
            sim_servo: true,
            connected: false,
            servo_present: false,
            status: "Not connected. Plug in the programmer, or tick Simulator.".into(),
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
            tele: None,
            peaks: PeakTracker::default(),
            flashing: false,
            flash_fraction: 0.0,
            flash_phase: String::new(),
            confirm: None,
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
        self.base = None;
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
                Event::Settings { identity, block } => {
                    self.firmware = identity.firmware();
                    self.model = block.model();
                    self.serial = block.serial();
                    self.manufactured = block
                        .manufacture_date()
                        .map(|(y, m, d)| format!("{y}-{m:02}-{d:02}"))
                        .unwrap_or_else(|| "?".into());
                    let s = EditableSettings::from_block(&block);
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
                        ControlSource::Unknown => "Unknown",
                    }
                    .into();
                    // The user pressed the joystick on the programmer to take control back: show it.
                    if self.position_enabled && t.source == ControlSource::Joystick && self.last_source == ControlSource::Laptop {
                        self.position_enabled = false;
                        self.log("Programmer joystick took control back.");
                        self.status = "Joystick has control. Tick the box to take it back.".into();
                    }
                    self.last_source = t.source;
                }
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
    fn has_changes(&self) -> bool {
        self.base.as_ref().is_some_and(|b| *b != self.s)
    }

    fn travel_changed(&self) -> bool {
        self.base.as_ref().is_some_and(|b| self.s.left_range != b.left_range || self.s.right_range != b.right_range || self.s.neutral != b.neutral)
    }

    /// The servo's block with the user's edits applied: exactly what Write would send. Unedited fields keep their bytes.
    fn edited_block(&self) -> Option<ConfigBlock> {
        let (orig, base) = (self.block.as_ref()?, self.base.as_ref()?);
        let mut b = orig.clone();
        self.s.apply(&mut b, base);
        Some(b)
    }

    fn write_clicked(&mut self) {
        if let Some(b) = self.edited_block() {
            self.send(Cmd::Write(b));
        }
    }

    fn save_clicked(&mut self) {
        let Some(block) = self.edited_block() else { return };
        let suggested = format!("{}.{}", self.model, settings_file::EXTENSION);
        let Some(path) = rfd::FileDialog::new()
            .set_title("Save settings")
            .set_file_name(suggested)
            .add_filter("Axon settings (*.axoncfg)", &[settings_file::EXTENSION])
            .save_file()
        else {
            return;
        };
        let file = SettingsFile { model: self.model.clone(), firmware: self.firmware.clone(), block };
        match std::fs::write(&path, file.to_text()) {
            Ok(()) => {
                self.status = format!("Saved settings to {}", path.display());
                self.log(self.status.clone());
            }
            Err(e) => {
                self.status = format!("Could not save: {e}");
                self.log(self.status.clone());
            }
        }
    }

    /// Opening a file loads only the editable settings into the window. Nothing is sent to the servo until Write, and the
    /// serial, date and every other byte are never taken from the file.
    fn open_clicked(&mut self) {
        let Some(path) = rfd::FileDialog::new().set_title("Open settings").add_filter("Axon settings (*.axoncfg)", &[settings_file::EXTENSION]).pick_file() else {
            return;
        };
        let file = match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| SettingsFile::parse(&t).map_err(|e| e.to_string())) {
            Ok(f) => f,
            Err(e) => {
                self.status = format!("Could not open the settings file: {e}");
                self.log(self.status.clone());
                return;
            }
        };
        if !file.model.eq_ignore_ascii_case(&self.model) {
            self.status = format!("This settings file is for {}, but the servo is {}. Nothing was loaded.", file.model, self.model);
            self.log(self.status.clone());
            return;
        }
        let loaded = EditableSettings::from_block(&file.block);
        let before = self.s.clone();
        let keep_sensitivity = loaded.sensitivity.is_none();
        self.s = loaded;
        if keep_sensitivity {
            self.s.sensitivity = before.sensitivity; // an unknown value in the file is never applied
        }
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.status = if self.has_changes() {
            format!("Loaded {name}. The values are in the window; click Write to send them to the servo.")
        } else {
            format!("Loaded {name}. It matches what the servo already has.")
        };
        self.log(self.status.clone());
    }

    fn start_flash(&mut self, recover: bool) {
        let Some(path) = rfd::FileDialog::new().set_title("Choose a firmware file (.sfm)").add_filter("Axon firmware (*.sfm)", &["sfm"]).pick_file() else {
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
        let servo_model = self.block.as_ref().map(|b| b.model()).unwrap_or_default();
        if !recover && !servo_model.eq_ignore_ascii_case(&image.model) {
            self.status = format!(
                "Firmware is for {} but the servo is {}. Nothing was changed.",
                image.model,
                if servo_model.is_empty() { "unknown".to_string() } else { servo_model }
            );
            self.log(self.status.clone());
            return;
        }
        let file = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let (lo, hi) = image.address_range();
        let what = format!(
            "{file}\nModel {}, bootloader {}, {} pages, {} records (0x{lo:04X}..0x{hi:04X}).",
            image.model,
            image.bootloader_id,
            image.erase_pages.len(),
            image.records.len()
        );
        self.confirm = Some(if recover {
            Confirm {
                title: "Recover servo".into(),
                message: format!(
                    "{what}\n\nUse this only when the servo does not respond. The programmer will put the servo into its update mode and write this firmware, replacing everything on it, including its settings.\n\nDo not unplug the programmer or the servo, and do not let the PC sleep, until it says Done. If it fails, run Recover again with the same file."
                ),
                button: "Recover".into(),
                image: Box::new(image),
                recover,
            }
        } else {
            Confirm {
                title: "Flash firmware".into(),
                message: format!(
                    "{what}\n\nThis erases the servo's current firmware and settings and writes this file.\n\nDo not unplug anything or let the PC sleep until it says Done. If it fails, use Recover to try again."
                ),
                button: "Flash".into(),
                image: Box::new(image),
                recover,
            }
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events();
        let idle = !self.flashing && self.confirm.is_none();

        // ---- top bar: connection, read/write, settings files and firmware ---------------------------------
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!self.connected && idle, Button::new("Connect")).clicked() {
                    self.send(Cmd::Connect { simulator: self.simulator });
                }
                if ui.add_enabled(self.connected && idle, Button::new("Disconnect")).clicked() {
                    self.send(Cmd::Disconnect);
                }
                ui.add_enabled(!self.connected, egui::Checkbox::new(&mut self.simulator, "Simulator"));
                if self.simulator {
                    if ui.checkbox(&mut self.sim_servo, "Sim servo").changed() {
                        self.send(Cmd::SimServoPlugged(self.sim_servo));
                    }
                    if ui.add_enabled(self.connected, Button::new("Sim: press joystick")).clicked() {
                        self.send(Cmd::SimPressJoystick);
                    }
                }
                ui.separator();
                if ui.add_enabled(self.servo_present && idle, Button::new("Read")).clicked() {
                    self.send(Cmd::Read);
                }
                if ui.add_enabled(self.servo_present && idle && self.block.is_some(), Button::new("Write")).clicked() {
                    self.write_clicked();
                }
                if self.has_changes() {
                    ui.colored_label(ORANGE, "Unsaved changes");
                }
                ui.separator();
                if ui.add_enabled(self.servo_present && idle && self.block.is_some(), Button::new("Open settings...")).on_hover_text("Load settings from a file into the window. Nothing is sent to the servo until you click Write.").clicked() {
                    self.open_clicked();
                }
                if ui.add_enabled(self.servo_present && idle && self.block.is_some(), Button::new("Save settings...")).on_hover_text("Save the settings shown in the window to a file.").clicked() {
                    self.save_clicked();
                }
                ui.separator();
                if ui.add_enabled(self.servo_present && idle, Button::new("Flash servo...")).on_hover_text("Flash a .sfm file to the detected servo (the model must match).").clicked() {
                    self.start_flash(false);
                }
                if ui.add_enabled(self.connected && idle, Button::new("Recover...")).on_hover_text("For a servo that no longer answers: flash a .sfm through the programmer's update mode.").clicked() {
                    self.start_flash(true);
                }
            });
            if self.flashing {
                ui.add(egui::ProgressBar::new(self.flash_fraction).text(self.flash_phase.clone()));
            }
            ui.add_space(4.0);
        });

        // ---- status bar -------------------------------------------------------------------------------------
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.add_space(2.0);
            ui.label(RichText::new(&self.status).strong());
            ui.label(RichText::new("Each Write erases and reprograms a flash page on the servo. Only fields verified in docs/hid-protocol.md are editable, and only the fields you change are written; every other byte stays exactly as read.").small().weak());
            ui.add_space(2.0);
        });

        // ---- main panel -------------------------------------------------------------------------------------
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                // identity
                ui.group(|ui| {
                    egui::Grid::new("identity").num_columns(4).spacing([24.0, 4.0]).show(ui, |ui| {
                        ui.weak("Model");
                        ui.strong(&self.model);
                        ui.weak("Firmware");
                        ui.strong(&self.firmware);
                        ui.end_row();
                        ui.weak("Serial");
                        ui.label(&self.serial);
                        ui.weak("Manufactured");
                        ui.label(&self.manufactured);
                        ui.end_row();
                    });
                });

                // settings
                let editable = self.servo_present && idle;
                ui.add_enabled_ui(editable, |ui| {
                    ui.group(|ui| {
                        ui.set_width(ui.available_width());
                        egui::Grid::new("settings").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                            ui.label("Sensitivity");
                            let text = self.s.sensitivity.map(|s| s.label()).unwrap_or("unknown (custom firmware)");
                            egui::ComboBox::from_id_salt("sensitivity").selected_text(text).show_ui(ui, |ui| {
                                for s in Sensitivity::ALL {
                                    ui.selectable_value(&mut self.s.sensitivity, Some(s), s.label());
                                }
                            });
                            ui.end_row();
                            ui.label("Damping factor");
                            ui.add(egui::Slider::new(&mut self.s.damping, 0.0..=255.0).fixed_decimals(0));
                            ui.end_row();
                            ui.label("PWM power");
                            ui.add(egui::Slider::new(&mut self.s.pwm_power, 0.0..=100.0).fixed_decimals(1).suffix(" %"));
                            ui.end_row();
                            ui.label("Inversion");
                            ui.checkbox(&mut self.s.inversion, "On");
                            ui.end_row();
                            ui.label("Soft start");
                            let ss_text = self.s.soft_start.map(|l| format!("Level {l}")).unwrap_or_else(|| "unknown (custom value)".into());
                            egui::ComboBox::from_id_salt("soft_start").selected_text(ss_text).show_ui(ui, |ui| {
                                for level in 1..=11u8 {
                                    ui.selectable_value(&mut self.s.soft_start, Some(level), format!("Level {level}"));
                                }
                            });
                            ui.end_row();
                            // Special signal modes: off by default, red when enabled; at most one at a time.
                            ui.label("Special signal");
                            ui.horizontal(|ui| {
                                for t in [SignalType::FutabaSr, SignalType::SanwaSr, SignalType::FutabaUr] {
                                    let on = self.s.signal_type == Some(t);
                                    if red_toggle(ui, on, t.label()).clicked() {
                                        self.s.signal_type = Some(if on { SignalType::Standard } else { t });
                                    }
                                }
                                if self.s.signal_type.is_none() {
                                    ui.weak("unknown (custom value)");
                                }
                            });
                            ui.end_row();
                            ui.label("On signal loss");
                            let ls_text = self.s.lose_signal.map(|m| m.label().to_string()).unwrap_or_else(|| "unknown (custom value)".into());
                            egui::ComboBox::from_id_salt("lose_signal").selected_text(ls_text).show_ui(ui, |ui| {
                                for m in LoseSignal::ALL {
                                    ui.selectable_value(&mut self.s.lose_signal, Some(m), m.label());
                                }
                            });
                            ui.end_row();
                            ui.label("Startup beep");
                            if red_toggle(ui, self.s.startup_beep, if self.s.startup_beep { "On" } else { "Off" }).clicked() {
                                self.s.startup_beep = !self.s.startup_beep;
                            }
                            ui.end_row();
                        });

                        // over load protection
                        ui.add_space(8.0);
                        ui.label("Over load protection");
                        egui::Grid::new("overload").num_columns(3).spacing([20.0, 6.0]).show(ui, |ui| {
                            ui.weak("");
                            ui.weak("Time");
                            ui.weak("Power limit");
                            ui.end_row();
                            for i in 0..3 {
                                ui.label(format!("Level {}", i + 1));
                                ui.add(egui::DragValue::new(&mut self.s.over_load_seconds[i]).speed(0.1).range(0.5..=19.5).fixed_decimals(1).suffix(" s"));
                                ui.add(egui::DragValue::new(&mut self.s.over_load_percent[i]).speed(0.5).range(10.0..=100.0).fixed_decimals(0).suffix(" %"));
                                ui.end_row();
                            }
                        });
                        ui.label(RichText::new("Drag the numbers, or double-click to type one.").small().weak());

                        ui.add_space(8.0);
                        ui.label("Travel");
                        ui.vertical_centered(|ui| {
                            range_gauge(ui, &mut self.gauge, &mut self.s.left_range, &mut self.s.right_range, self.s.neutral, self.live_pulse, editable);
                        });
                        ui.vertical_centered(|ui| {
                            ui.horizontal(|ui| {
                                ui.add_space((ui.available_width() - 470.0).max(0.0) / 2.0);
                                nudge(ui, "L", &mut self.s.left_range, 1.0, 10.0, 250.0);
                                ui.add_space(16.0);
                                ui.strong("Center");
                                if ui.small_button("-").clicked() {
                                    self.s.neutral = (self.s.neutral - 1.0).max(-NEUTRAL_LIMIT);
                                }
                                ui.label(format!("{:+.0}", self.s.neutral));
                                if ui.small_button("+").clicked() {
                                    self.s.neutral = (self.s.neutral + 1.0).min(NEUTRAL_LIMIT);
                                }
                                if ui.small_button("Reset").clicked() {
                                    self.s.neutral = 0.0;
                                }
                                ui.add_space(16.0);
                                nudge(ui, "R", &mut self.s.right_range, 1.0, 10.0, 250.0);
                            });
                        });
                        if self.travel_changed() {
                            ui.vertical_centered(|ui| ui.colored_label(ORANGE, "Changed. Click Write to save it to the servo."));
                        }
                        ui.vertical_centered(|ui| ui.label(RichText::new("Drag the round handles, or use the buttons. The needle shows the pulse the programmer is driving now. The scale is a visual aid.").small().weak()));
                    });
                });

                // current indication (the stock window's panel: voltage, current, power, peaks)
                ui.group(|ui| {
                    ui.set_width(ui.available_width());
                    ui.label("Current indication");
                    let t = self.tele;
                    ui.horizontal(|ui| {
                        ammeter(ui, t.map(|t| t.current_a).unwrap_or(0.0));
                        ui.vertical(|ui| {
                            egui::Grid::new("current").num_columns(2).spacing([20.0, 5.0]).show(ui, |ui| {
                                ui.label("Output");
                                ui.horizontal(|ui| {
                                    let (dot, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                                    let good = t.is_some_and(|t| t.power_good);
                                    ui.painter().circle_filled(dot.center(), 5.0, if good { Color32::from_rgb(173, 255, 47) } else { Color32::from_gray(120) });
                                    ui.strong(match t {
                                        Some(t) => format!("{:.1} V", t.voltage_v),
                                        None => "-".into(),
                                    });
                                });
                                ui.end_row();
                                ui.label("Current");
                                ui.strong(t.map(|t| format!("{:.2} A", t.current_a)).unwrap_or_else(|| "-".into()));
                                ui.end_row();
                                ui.label("Power");
                                ui.strong(t.map(|t| format!("{:.1} W", t.power_w())).unwrap_or_else(|| "-".into()));
                                ui.end_row();
                                ui.label("Peak current");
                                ui.label(format!("{:.1} A", self.peaks.peak_current_a));
                                ui.end_row();
                                ui.label("Peak power");
                                ui.label(format!("{:.1} W", self.peaks.peak_power_w));
                                ui.end_row();
                            });
                            if ui.small_button("Reset peaks").clicked() {
                                self.peaks.reset();
                            }
                        });
                    });
                });

                // position
                ui.group(|ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.strong(format!("Control: {}", self.control_text));
                        ui.add(egui::ProgressBar::new((self.live_pulse - 500.0) / 2000.0).desired_width(220.0));
                        ui.label(format!("Output: {:.0} us", self.live_pulse));
                    });
                    ui.add_enabled_ui(self.servo_present && idle, |ui| {
                        if ui.checkbox(&mut self.position_enabled, "Take control from the joystick (this MOVES the servo)").changed() && self.position_enabled {
                            self.pulse = pulse::NEUTRAL_US as f32;
                            self.send(Cmd::TakeControl);
                        }
                        ui.add_enabled_ui(self.position_enabled, |ui| {
                            if ui.add(egui::Slider::new(&mut self.pulse, 500.0..=2500.0).fixed_decimals(0).suffix(" us")).changed() {
                                self.send(Cmd::SetPulse(self.pulse.round() as i32));
                            }
                            ui.horizontal(|ui| {
                                for p in pulse::PRESETS {
                                    if ui.button(p.to_string()).clicked() {
                                        self.pulse = p as f32;
                                        self.send(Cmd::SetPulse(p as i32));
                                    }
                                }
                            });
                        });
                        // Mode (0xA9): Manual, or Auto Level 1..8 = the programmer sweeps the servo by itself.
                        ui.add_enabled_ui(self.position_enabled, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Mode");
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
                                    ui.colored_label(egui::Color32::from_rgb(200, 40, 40), "sweeping - this MOVES the servo");
                                }
                            });
                        });
                    });
                });

                // log
                ui.group(|ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical().id_salt("log").max_height(150.0).stick_to_bottom(true).show(ui, |ui| {
                        for line in &self.log {
                            ui.monospace(line);
                        }
                    });
                });
            });
        });

        // ---- confirmation box -------------------------------------------------------------------------------
        if let Some(c) = &self.confirm {
            let (title, message, button) = (c.title.clone(), c.message.clone(), c.button.clone());
            let mut decision: Option<bool> = None;
            egui::Window::new(title).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.set_max_width(480.0);
                ui.label(message);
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

/// `L [-] 250 [+]`
fn nudge(ui: &mut egui::Ui, label: &str, value: &mut f32, step: f32, min: f32, max: f32) {
    ui.strong(label);
    if ui.small_button("-").clicked() {
        *value = (*value - step).max(min);
    }
    ui.label(format!("{:.0}", *value));
    if ui.small_button("+").clicked() {
        *value = (*value + step).min(max);
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([860.0, 900.0]).with_min_inner_size([560.0, 480.0]).with_title("Axon Programmer"),
        ..Default::default()
    };
    eframe::run_native("Axon Programmer", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
