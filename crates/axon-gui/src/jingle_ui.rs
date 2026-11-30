//! The startup jingle editor window: one ringtone box, a pitch correction and a summary.

use axon_core::update::jingle::{self, Prefs, DEFAULT_RTTTL};
use eframe::egui::{self, Align2, Button, RichText};

use crate::theme::{danger_text, group_box};

pub struct Editor {
    pub prefs: Prefs,
}

impl Editor {
    pub fn new(prefs: Prefs) -> Self {
        Editor { prefs }
    }
}

pub enum Outcome {
    Open,
    Cancel,
    Save(Prefs),
}

pub const HELP_PATCH: &str = "When on, every Servo Mode firmware you flash from this app (a built-in one or a file) gets this jingle in place of the stock startup beep. CR Mode firmware and Recover are never changed. The servo's Startup beep setting still turns it on or off.";
const HELP_RINGTONE: &str = "A ringtone in RTTTL notation: name:b=tempo,o=octave,d=length:notes. A note is an optional length (1, 2, 4, 8, 16, 32), the letter a to g (p is a pause), an optional # and an optional octave; a dot after the note makes it 1.5 times as long. The servo can only play about 1.5 to 8 kHz, so the tune is moved up by whole octaves to fit.";
const HELP_PITCH: &str = "Moves every note up or down by the same percentage. The chip's clock is not known exactly, so the notes can sound higher or lower than their names. If the whole tune sounds too high, set this below 100.";

pub fn show(ctx: &egui::Context, editor: &mut Editor) -> Outcome {
    let mut outcome = Outcome::Open;
    // 480 points on a desktop, but never wider than a phone screen.
    let width = (ctx.screen_rect().width() - 48.0).clamp(240.0, 480.0);
    egui::Window::new("Startup jingle").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        ui.set_width(width);
        let prefs = &mut editor.prefs;

        group_box(ui, "Patching", Some(HELP_PATCH), |ui| {
            ui.checkbox(&mut prefs.enabled, "Patch this jingle into every firmware I flash");
        });

        group_box(ui, "Ringtone (RTTTL)", Some(HELP_RINGTONE), |ui| {
            let edit = ui.add(
                egui::TextEdit::multiline(&mut prefs.rtttl)
                    .font(egui::TextStyle::Monospace)
                    .desired_rows(5)
                    .desired_width(f32::INFINITY)
                    .hint_text("Name:b=95,o=5,d=4:c4,8c6,8d#6,8f6"),
            );
            crate::touch::tap_text(&edit, &mut prefs.rtttl, "Ringtone (RTTTL)", true);
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label("Pitch correction").on_hover_text(HELP_PITCH);
                let r = ui.add(egui::DragValue::new(&mut prefs.scale_percent).range(50..=200).speed(crate::touch::drag_speed(0.5)).suffix(" %")).on_hover_text(HELP_PITCH);
                crate::touch::tap_number(&r, &mut prefs.scale_percent, 50.0, 200.0, "Pitch correction (%)");
                if ui.button("Reset to the default jingle").clicked() {
                    prefs.rtttl = DEFAULT_RTTTL.to_string();
                    prefs.scale_percent = 100;
                }
            });
        });

        // What the ringtone turns into.
        let result = prefs.resolve().and_then(|(j, moved)| jingle::plan(&j, prefs.scale_percent).map(|p| (j.steps.len(), moved, p)));
        let ok = result.is_ok();
        match &result {
            Ok((count, moved, plan)) => {
                let moved = if *moved == 0 { String::new() } else { format!(" Moved {moved:+} octaves to fit the servo.") };
                ui.label(format!("{count} notes and pauses, about {:.1} s, motor driven {:.1} s.{moved}", plan.total_ms / 1000.0, plan.driven_ms / 1000.0));
                if plan.beyond_checked_length {
                    ui.label(RichText::new(format!("Longer than the {:.2} s of motor drive the safety checks covered (3x the stock beep). The motor and its driver can warm up. There is no limit; this is your call.", jingle::max_driven_ms() / 1000.0)).color(danger_text(ui.visuals().dark_mode)));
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
            if ui.add_enabled(ok, Button::new(RichText::new("Save").strong())).clicked() {
                outcome = Outcome::Save(prefs.clone());
            }
        });
    });
    outcome
}
