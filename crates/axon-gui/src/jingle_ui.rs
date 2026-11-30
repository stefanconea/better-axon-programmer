//! The startup jingle editor window.

use axon_core::update::jingle::{self, Jingle, Prefs, Step};
use eframe::egui::{self, Align2, Button, RichText};

use crate::theme::{danger_text, group_box};

/// Lowest and highest note offered in the editor (C3 to C9; the limits in `jingle::plan` are what really apply).
const LOWEST: u8 = 48;
const HIGHEST: u8 = 108;

pub struct Editor {
    pub prefs: Prefs,
    rtttl: String,
    import_message: String,
}

impl Editor {
    pub fn new(prefs: Prefs) -> Self {
        Editor { prefs, rtttl: String::new(), import_message: String::new() }
    }
}

pub enum Outcome {
    Open,
    Cancel,
    Save(Prefs),
}

pub const HELP_PATCH: &str = "When on, every Servo Mode firmware you flash from this app (a built-in one or a file) gets your jingle in place of the stock startup beep. CR Mode firmware and Recover are never changed. The servo's Startup beep setting still turns it on or off.";
pub const HELP_PITCH: &str = "Moves every note up or down by the same percentage. The chip's clock is not known exactly, so the notes can sound higher or lower than their names. If the whole tune sounds too high, set this below 100.";

pub fn show(ctx: &egui::Context, editor: &mut Editor) -> Outcome {
    let mut outcome = Outcome::Open;
    egui::Window::new("Startup jingle").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        ui.set_max_width(460.0);
        let prefs = &mut editor.prefs;
        group_box(ui, "Patching", Some(HELP_PATCH), |ui| {
            ui.checkbox(&mut prefs.enabled, "Patch this jingle into every firmware I flash");
        });

        let mut steps = prefs.jingle.steps.clone();
        let (mut remove, mut up, mut down) = (None, None, None);
        let count = steps.len();
        egui::ScrollArea::vertical().max_height(260.0).auto_shrink([true, true]).show(ui, |ui| {
            egui::Grid::new("jingle_steps").num_columns(5).spacing([10.0, 4.0]).show(ui, |ui| {
                for (i, step) in steps.iter_mut().enumerate() {
                    ui.label(format!("{}", i + 1));
                    match step {
                        Step::Note { midi, ms } => {
                            let drag = egui::DragValue::new(midi)
                                .range(LOWEST..=HIGHEST)
                                .speed(0.1)
                                .custom_formatter(|v, _| jingle::note_name(v as u8))
                                .custom_parser(|s| jingle::parse_note(s.trim()).map(|n| n as f64));
                            ui.add(drag);
                            ui.add(egui::DragValue::new(ms).range(jingle::MIN_STEP_MS..=jingle::MAX_STEP_MS).speed(1.0).suffix(" ms"));
                        }
                        Step::Rest { ms } => {
                            ui.label("rest");
                            ui.add(egui::DragValue::new(ms).range(1..=jingle::MAX_STEP_MS).speed(1.0).suffix(" ms"));
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(i > 0, Button::new("Up").small()).clicked() {
                            up = Some(i);
                        }
                        if ui.add_enabled(i + 1 < count, Button::new("Down").small()).clicked() {
                            down = Some(i);
                        }
                        if ui.small_button("Delete").clicked() {
                            remove = Some(i);
                        }
                    });
                    ui.end_row();
                }
            });
        });
        if let Some(i) = remove {
            steps.remove(i);
        } else if let Some(i) = up {
            steps.swap(i, i - 1);
        } else if let Some(i) = down {
            steps.swap(i, i + 1);
        }
        ui.horizontal(|ui| {
            if ui.button("Add note").clicked() {
                let midi = steps.iter().rev().find_map(|s| if let Step::Note { midi, .. } = s { Some(*midi) } else { None }).unwrap_or(91);
                steps.push(Step::Note { midi, ms: 100 });
            }
            if ui.button("Add rest").clicked() {
                steps.push(Step::Rest { ms: 50 });
            }
            if ui.button("Reset to the default jingle").clicked() {
                steps = Jingle::default().steps;
            }
        });
        prefs.jingle.steps = steps;

        ui.collapsing("Import a ringtone (RTTTL)", |ui| {
            ui.label("Paste a ringtone such as Name:b=95,o=5,d=4:c4,8c6,8d#6. It replaces the steps above.");
            ui.add(egui::TextEdit::multiline(&mut editor.rtttl).desired_rows(2).desired_width(f32::INFINITY));
            if ui.add_enabled(!editor.rtttl.trim().is_empty(), Button::new("Import")).clicked() {
                match jingle::parse_rtttl(&editor.rtttl) {
                    Ok((j, moved)) => {
                        prefs.jingle = j;
                        editor.import_message = format!("Imported {} steps. The tune was moved {moved:+} octaves to fit the servo's range (about 1.5 to 8 kHz); notes still outside it were moved by octaves on their own.", prefs.jingle.steps.len());
                    }
                    Err(e) => editor.import_message = e.to_string(),
                }
            }
            if !editor.import_message.is_empty() {
                ui.label(&editor.import_message);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Pitch correction").on_hover_text(HELP_PITCH);
            ui.add(egui::DragValue::new(&mut prefs.scale_percent).range(50..=200).speed(0.5).suffix(" %")).on_hover_text(HELP_PITCH);
        });
        ui.separator();

        let plan = jingle::plan(&prefs.jingle, prefs.scale_percent);
        match &plan {
            Ok(p) => {
                ui.label(format!("About {:.1} s long. The motor is driven for {:.1} s.", p.total_ms / 1000.0, p.driven_ms / 1000.0));
                if p.beyond_checked_length {
                    ui.label(RichText::new(format!("This is longer than the {:.2} s of motor drive the safety checks covered (3x the stock beep). The motor and its driver can warm up. There is no limit; this is your call.", jingle::max_driven_ms() / 1000.0)).color(danger_text(ui.visuals().dark_mode)));
                }
            }
            Err(e) => {
                ui.label(RichText::new(e.to_string()).color(danger_text(ui.visuals().dark_mode)));
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                outcome = Outcome::Cancel;
            }
            if ui.add_enabled(plan.is_ok() && !prefs.jingle.steps.is_empty(), Button::new(RichText::new("Save").strong())).clicked() {
                outcome = Outcome::Save(prefs.clone());
            }
        });
    });
    outcome
}
