//! The startup jingle editor window: one ringtone box, a pitch correction and a summary.

use axon_core::update::jingle::{self, Prefs, DEFAULT_RTTTL};
use eframe::egui::{self, Align2, Button, RichText};

use crate::theme::{danger_text, group_box};

pub struct Editor {
    pub prefs: Prefs,
    playback: Option<crate::platform::Playback>,
    play_error: String,
}

impl Editor {
    pub fn new(prefs: Prefs) -> Self {
        Editor { prefs, playback: None, play_error: String::new() }
    }

    fn playing(&self) -> bool {
        self.playback.as_ref().is_some_and(|p| p.is_playing())
    }

    fn toggle_playback(&mut self) {
        if self.playing() {
            if let Some(p) = self.playback.take() {
                p.stop();
            }
            return;
        }
        self.play_error.clear();
        let samples = self.prefs.resolve().map(|(j, _)| jingle::render(&j, self.prefs.scale_percent, 44_100));
        match samples {
            Ok(samples) => match crate::platform::play(samples, 44_100) {
                Ok(p) => self.playback = Some(p),
                Err(e) => self.play_error = e,
            },
            Err(e) => self.play_error = e.to_string(),
        }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        if let Some(p) = self.playback.take() {
            p.stop();
        }
    }
}

pub enum Outcome {
    Open,
    Cancel,
    Save(Prefs),
}

pub const HELP_PATCH: &str = "When on, every Servo Mode firmware you flash from this app (a built-in one or a file) gets this jingle in place of the stock startup beep. CR Mode firmware and Recover are never changed. The servo's Startup beep setting still turns it on or off.";
const HELP_RINGTONE: &str = "A ringtone in RTTTL notation: name:b=tempo,o=octave,d=length:notes. A note is an optional length (1, 2, 4, 8, 16, 32), the letter a to g (p is a pause), an optional # and an optional octave; a dot after the note makes it 1.5 times as long. The servo can only play about 1.5 to 8 kHz, so the tune is moved up by whole octaves to fit.";
const HELP_PLAY: &str = "Plays the jingle through this device's speaker as the servo would play it: the same notes, moved into the servo's range and with the pitch correction applied, as a square wave. The real servo sounds rougher, and its absolute pitch can differ.";
const HELP_PITCH: &str = "Moves every note up or down by the same percentage. The chip's clock is not known exactly, so the notes can sound higher or lower than their names. If the whole tune sounds too high, set this below 100.";

fn token_ranges(rtttl: &str) -> Vec<std::ops::Range<usize>> {
    let Some(start) = rtttl.match_indices(':').nth(1).map(|(i, _)| i + 1) else { return Vec::new() };
    let mut ranges = Vec::new();
    let mut from = start;
    for piece in rtttl[start..].split(',') {
        let lead = piece.len() - piece.trim_start().len();
        let trimmed = piece.trim();
        if !trimmed.is_empty() {
            ranges.push(from + lead..from + lead + trimmed.len());
        }
        from += piece.len() + 1;
    }
    ranges
}

fn active_token(prefs: &Prefs, elapsed_ms: f64) -> Option<std::ops::Range<usize>> {
    let (jingle, _) = prefs.resolve().ok()?;
    let ranges = token_ranges(&prefs.rtttl);
    if ranges.len() != jingle.steps.len() {
        return None;
    }
    let index = jingle::step_times(&jingle).iter().position(|&(from, to)| elapsed_ms >= from && elapsed_ms < to)?;
    ranges.get(index).cloned()
}

pub fn show(ctx: &egui::Context, editor: &mut Editor) -> Outcome {
    let mut outcome = Outcome::Open;
    let mut play_clicked = false;
    let playing = editor.playing();
    let play_error = editor.play_error.clone();

    let width = (ctx.screen_rect().width() - 48.0).clamp(240.0, 480.0);
    egui::Window::new("Startup jingle").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        ui.set_width(width);
        let highlight = if playing { editor.playback.as_ref().and_then(|p| active_token(&editor.prefs, p.elapsed_ms())) } else { None };
        let prefs = &mut editor.prefs;

        group_box(ui, "Patching", Some(HELP_PATCH), |ui| {
            ui.checkbox(&mut prefs.enabled, "Patch this jingle into every firmware I flash");
        });

        group_box(ui, "Ringtone (RTTTL)", Some(HELP_RINGTONE), |ui| {
            let mut layouter = |ui: &egui::Ui, text: &str, wrap_width: f32| {
                let font = egui::TextStyle::Monospace.resolve(ui.style());
                let plain = egui::TextFormat { font_id: font.clone(), color: ui.visuals().text_color(), ..Default::default() };
                let lit = egui::TextFormat { font_id: font, color: egui::Color32::BLACK, background: egui::Color32::from_rgb(0xF0, 0xA0, 0x40), ..Default::default() };
                let mut job = egui::text::LayoutJob::default();
                job.wrap.max_width = wrap_width;
                match highlight.as_ref().filter(|r| text.is_char_boundary(r.start) && text.is_char_boundary(r.end) && r.end <= text.len()) {
                    Some(r) => {
                        job.append(&text[..r.start], 0.0, plain.clone());
                        job.append(&text[r.clone()], 0.0, lit);
                        job.append(&text[r.end..], 0.0, plain);
                    }
                    None => job.append(text, 0.0, plain),
                }
                ui.fonts(|f| f.layout_job(job))
            };
            let edit = ui.add(
                egui::TextEdit::multiline(&mut prefs.rtttl)
                    .font(egui::TextStyle::Monospace)
                    .layouter(&mut layouter)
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

        if !play_error.is_empty() {
            ui.label(RichText::new(&play_error).color(danger_text(ui.visuals().dark_mode)));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(ok, Button::new(if playing { "Stop" } else { "Play" })).on_hover_text(HELP_PLAY).clicked() {
                play_clicked = true;
            }
            if ui.button("Cancel").clicked() {
                outcome = Outcome::Cancel;
            }
            if ui.add_enabled(ok, Button::new(RichText::new("Save").strong())).clicked() {
                outcome = Outcome::Save(prefs.clone());
            }
        });
    });
    if play_clicked {
        editor.toggle_playback();
    }
    if editor.playing() {
        ctx.request_repaint_after(std::time::Duration::from_millis(30));
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_ranges_point_at_the_notes() {
        let text = "Name:b=95,o=5,d=4:c4, 8d#6 ,p,\n16a";
        let tokens: Vec<&str> = token_ranges(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(tokens, ["c4", "8d#6", "p", "16a"]);
        assert!(token_ranges("nonsense").is_empty());
    }

    #[test]
    fn the_active_token_follows_the_clock() {
        let prefs = Prefs::default();
        let first = active_token(&prefs, 10.0).unwrap();
        let last = active_token(&prefs, 330.0).unwrap();
        assert_eq!(&prefs.rtttl[first], "g");
        assert_eq!(&prefs.rtttl[last], "8g7.");
        assert!(active_token(&prefs, 5_000.0).is_none());
    }
}
