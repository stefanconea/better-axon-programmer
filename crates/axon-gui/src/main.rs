// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod gauge;
mod worker;

use std::time::Instant;

use axon_core::pulse;
use axon_core::update::SfmFile;
use axon_core::{ConfigBlock, ControlSource, Sensitivity};
use eframe::egui::{self, Align2, Button, Color32, RichText};
use gauge::{range_gauge, GaugeState};
use worker::{Cmd, Event, WorkerHandle};

const NEUTRAL_LIMIT: f32 = 100.0;

struct Confirm {
    title: String,
    message: String,
    button: String,
    image: Box<SfmFile>,
    recover: bool,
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
    over_load: String,
    block: Option<ConfigBlock>,

    // editable settings (only fields verified in docs/hid-protocol.md)
    sensitivity: Option<Sensitivity>,
    damping: f32,
    pwm: f32,
    inversion: bool,
    left: f32,
    right: f32,
    neutral: f32,
    gauge: GaugeState,

    // position control (moves the servo; off until the user ticks the box)
    position_enabled: bool,
    pulse: f32,
    live_pulse: f32,
    control_text: String,
    last_source: ControlSource,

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
            over_load: "-".into(),
            block: None,
            sensitivity: Some(Sensitivity::UltraHigh),
            damping: 0.0,
            pwm: 0.0,
            inversion: false,
            left: 250.0,
            right: 250.0,
            neutral: 0.0,
            gauge: GaugeState::default(),
            position_enabled: false,
            pulse: pulse::NEUTRAL_US as f32,
            live_pulse: pulse::NEUTRAL_US as f32,
            control_text: "-".into(),
            last_source: ControlSource::Unknown,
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
        self.servo_present = false;
        self.position_enabled = false;
        self.model = "-".into();
        self.firmware = "-".into();
        self.serial = "-".into();
        self.manufactured = "-".into();
        self.over_load = "-".into();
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
                    self.sensitivity = block.sensitivity();
                    self.damping = block.damping() as f32;
                    self.pwm = block.pwm_power_percent() as f32;
                    self.inversion = block.inversion();
                    self.left = block.left_range() as f32;
                    self.right = block.right_range() as f32;
                    self.neutral = block.neutral() as f32;
                    self.over_load = (1..=3)
                        .map(|l| format!("L{l} {} s / {}%", block.over_load_seconds(l), block.over_load_percent(l)))
                        .collect::<Vec<_>>()
                        .join("   ");
                    self.block = Some(*block);
                    self.servo_present = true;
                }
                Event::Telemetry(t) => {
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
                    self.status = format!("{}: {} ({}/{})", if self.flashing { "Updating" } else { "Update" }, p.phase, p.done, p.total);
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

    fn range_changed(&self) -> bool {
        self.block.as_ref().is_some_and(|b| {
            self.left.round() as i32 != b.left_range() as i32 || self.right.round() as i32 != b.right_range() as i32 || self.neutral.round() as i32 != b.neutral() as i32
        })
    }

    fn write_clicked(&mut self) {
        let Some(orig) = &self.block else { return };
        let mut next = orig.clone();
        if let Some(s) = self.sensitivity {
            next.set_sensitivity(s);
        }
        next.set_damping(self.damping.round().clamp(0.0, 255.0) as u8);
        next.set_pwm_power_percent(self.pwm as f64);
        next.set_inversion(self.inversion);
        next.set_left_range(self.left.round() as i32);
        next.set_right_range(self.right.round() as i32);
        next.set_neutral(self.neutral.round().clamp(-NEUTRAL_LIMIT, NEUTRAL_LIMIT) as i16);
        self.send(Cmd::Write(next));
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

        // ---- top bar: connection, read/write and firmware --------------------------------------------------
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
            ui.label(RichText::new("Each Write erases and reprograms a flash page on the servo. Only fields verified in docs/hid-protocol.md are editable; every other byte is written back exactly as read.").small().weak());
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
                            let text = self.sensitivity.map(|s| s.label()).unwrap_or("unknown (custom firmware)");
                            egui::ComboBox::from_id_salt("sensitivity").selected_text(text).show_ui(ui, |ui| {
                                for s in Sensitivity::ALL {
                                    ui.selectable_value(&mut self.sensitivity, Some(s), s.label());
                                }
                            });
                            ui.end_row();
                            ui.label("Damping factor");
                            ui.add(egui::Slider::new(&mut self.damping, 0.0..=255.0).fixed_decimals(0));
                            ui.end_row();
                            ui.label("PWM power");
                            ui.add(egui::Slider::new(&mut self.pwm, 0.0..=100.0).fixed_decimals(1).suffix(" %"));
                            ui.end_row();
                            ui.label("Inversion");
                            ui.checkbox(&mut self.inversion, "On");
                            ui.end_row();
                        });

                        ui.add_space(6.0);
                        ui.label("Travel");
                        ui.vertical_centered(|ui| {
                            range_gauge(ui, &mut self.gauge, &mut self.left, &mut self.right, self.neutral, self.live_pulse, editable);
                        });
                        ui.vertical_centered(|ui| {
                            ui.horizontal(|ui| {
                                ui.add_space((ui.available_width() - 470.0).max(0.0) / 2.0);
                                nudge(ui, "L", &mut self.left, 1.0, 10.0, 250.0);
                                ui.add_space(16.0);
                                ui.strong("Center");
                                if ui.small_button("-").clicked() {
                                    self.neutral = (self.neutral - 1.0).max(-NEUTRAL_LIMIT);
                                }
                                ui.label(format!("{:+.0}", self.neutral));
                                if ui.small_button("+").clicked() {
                                    self.neutral = (self.neutral + 1.0).min(NEUTRAL_LIMIT);
                                }
                                if ui.small_button("Reset").clicked() {
                                    self.neutral = 0.0;
                                }
                                ui.add_space(16.0);
                                nudge(ui, "R", &mut self.right, 1.0, 10.0, 250.0);
                            });
                        });
                        if self.range_changed() {
                            ui.vertical_centered(|ui| ui.colored_label(Color32::from_rgb(0xC7, 0x77, 0x00), "Changed. Click Write to save it to the servo."));
                        }
                        ui.vertical_centered(|ui| ui.label(RichText::new("Drag the round handles, or use the buttons. The needle shows the pulse the programmer is driving now. The scale is a visual aid.").small().weak()));

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Over load");
                            ui.weak(&self.over_load);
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
        viewport: egui::ViewportBuilder::default().with_inner_size([820.0, 820.0]).with_min_inner_size([560.0, 480.0]).with_title("Axon Programmer"),
        ..Default::default()
    };
    eframe::run_native("Axon Programmer", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
