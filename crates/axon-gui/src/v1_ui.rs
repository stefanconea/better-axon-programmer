//! The window for a v1 servo (the older Axon servos, their own programmer): every setting of the stock v1 window.
//! Write sends the servo's whole settings block back with only the changed settings re-encoded; every other byte keeps
//! the value it was read with. See `axon_core::v1::V1Settings` for where each value lives and how it is encoded.

use axon_core::v1::{
    V1Block, V1Identity, V1LosePpm, V1PpmRange, V1Sensitivity, V1Settings, V1Signal, DAMPING_LIMITS, LEVEL_POWER_LIMITS,
    LEVEL_TIME_LIMITS, MAX_POWER_LIMITS, NEUTRAL_LIMITS, RANGE_LIMITS,
};
use eframe::egui::{self, RichText};

use crate::field_label;
use crate::theme::group_box;

const HELP_V1: &str = "v1 servo. A * marks a setting you changed that is not written yet. Write re-encodes only the settings marked *; every other byte of the servo's settings is sent back exactly as it was read.";
const HELP_PPM: &str = "Standard signal range. The stock v1 program keeps this slider hidden, so it is shown here but not offered for editing; Narrow Band and SANWA SSR use their own fixed ranges.";
const HELP_OVERLOAD: &str = "Over Load protection: after each level's time under load the servo limits its power to that level's percentage.";

pub struct V1State {
    pub block: Option<V1Block>,
    pub base: Option<V1Settings>,
    pub edits: Option<V1Settings>,
    pub version: String,
}

impl Default for V1State {
    fn default() -> Self {
        Self { block: None, base: None, edits: None, version: "-".into() }
    }
}

impl V1State {
    pub fn load(&mut self, identity: V1Identity, block: V1Block) {
        let s = V1Settings::from_block(&block);
        self.edits = Some(s);
        self.base = Some(s);
        self.version = identity.version();
        self.block = Some(block);
    }

    pub fn clear(&mut self) {
        *self = V1State::default();
    }

    /// Number of settings changed and not written yet.
    pub fn changes(&self) -> usize {
        match (&self.edits, &self.base) {
            (Some(e), Some(b)) => e.changed(b),
            _ => 0,
        }
    }

    /// The block to write: as read, with only the changed settings re-encoded.
    pub fn block_to_write(&self) -> Option<V1Block> {
        Some(self.edits.as_ref()?.apply(self.block.as_ref()?, self.base.as_ref()?))
    }

    pub fn revert(&mut self) {
        self.edits = self.base;
    }
}

/// Left column for a v1 servo: identity and every setting.
pub fn settings_panel(ui: &mut egui::Ui, st: &mut V1State, editable: bool) {
    group_box(ui, "Servo (v1)", None, |ui| {
        egui::Grid::new("v1_identity").num_columns(4).spacing([16.0, 2.0]).show(ui, |ui| {
            ui.label("Name");
            ui.strong(st.block.as_ref().map(|b| b.name()).filter(|n| !n.is_empty()).unwrap_or_else(|| "-".into()));
            ui.label("Version");
            ui.strong(&st.version);
            ui.end_row();
        });
    });

    let (Some(base), Some(s)) = (st.base, st.edits.as_mut()) else {
        group_box(ui, "Settings (v1)", Some(HELP_V1), |ui| {
            ui.label(RichText::new("Waiting for a v1 servo...").italics());
        });
        return;
    };

    group_box(ui, "Settings (v1)", Some(HELP_V1), |ui| {
        ui.add_enabled_ui(editable, |ui| {
            egui::Grid::new("v1_settings").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
                field_label(ui, "Sensitivity", s.sensitivity != base.sensitivity);
                egui::ComboBox::from_id_salt("v1_sensitivity").selected_text(s.sensitivity.label()).show_ui(ui, |ui| {
                    for v in V1Sensitivity::ALL {
                        ui.selectable_value(&mut s.sensitivity, v, v.label());
                    }
                });
                ui.end_row();

                field_label(ui, "Range", s.range != base.range);
                ui.add(egui::Slider::new(&mut s.range, RANGE_LIMITS.0..=RANGE_LIMITS.1));
                ui.end_row();

                field_label(ui, "Middle position", s.neutral != base.neutral);
                ui.add(egui::Slider::new(&mut s.neutral, NEUTRAL_LIMITS.0..=NEUTRAL_LIMITS.1));
                ui.end_row();

                field_label(ui, "Max power", s.max_power != base.max_power);
                ui.horizontal(|ui| {
                    ui.add(egui::Slider::new(&mut s.max_power, MAX_POWER_LIMITS.0..=MAX_POWER_LIMITS.1));
                    ui.label(format!("{:.1} %", s.max_power as f32 * 100.0 / 255.0));
                });
                ui.end_row();

                field_label(ui, "Damping factor", s.damping != base.damping);
                ui.add(egui::Slider::new(&mut s.damping, DAMPING_LIMITS.0..=DAMPING_LIMITS.1));
                ui.end_row();

                field_label(ui, "Lose PPM", s.lose_ppm != base.lose_ppm);
                egui::ComboBox::from_id_salt("v1_lose_ppm").selected_text(s.lose_ppm.label()).show_ui(ui, |ui| {
                    for v in V1LosePpm::ALL {
                        ui.selectable_value(&mut s.lose_ppm, v, v.label());
                    }
                });
                ui.end_row();

                field_label(ui, "Signal", s.signal != base.signal);
                // the standard range is not editable (hidden in the stock window): keep whatever the servo had
                let standard = match base.signal {
                    V1Signal::Standard(r) => V1Signal::Standard(r),
                    _ => V1Signal::Standard(V1PpmRange::Wide),
                };
                egui::ComboBox::from_id_salt("v1_signal").selected_text(s.signal.label()).show_ui(ui, |ui| {
                    for v in [standard, V1Signal::NarrowBand, V1Signal::SanwaSsr] {
                        ui.selectable_value(&mut s.signal, v, v.label());
                    }
                })
                .response
                .on_hover_text(HELP_PPM);
                ui.end_row();

                field_label(ui, "Soft start", s.soft_start != base.soft_start);
                ui.checkbox(&mut s.soft_start, "On");
                ui.end_row();

                field_label(ui, "Inversion", s.inversion != base.inversion);
                ui.checkbox(&mut s.inversion, "On");
                ui.end_row();
            });
        });
    });

    group_box(ui, "Over Load protection (v1)", Some(HELP_OVERLOAD), |ui| {
        ui.add_enabled_ui(editable, |ui| {
            ui.horizontal(|ui| {
                field_label(ui, "Protection", s.overload != base.overload);
                ui.checkbox(&mut s.overload, "On");
            });
            ui.add_enabled_ui(s.overload, |ui| {
                egui::Grid::new("v1_levels").num_columns(3).spacing([12.0, 3.0]).show(ui, |ui| {
                    for i in 0..3 {
                        field_label(ui, &format!("Level {}", i + 1), s.levels[i] != base.levels[i]);
                        ui.add(
                            egui::DragValue::new(&mut s.levels[i].power_pct)
                                .range(LEVEL_POWER_LIMITS.0..=LEVEL_POWER_LIMITS.1)
                                .speed(0.1)
                                .fixed_decimals(1)
                                .suffix(" %"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.levels[i].time_s)
                                .range(LEVEL_TIME_LIMITS.0..=LEVEL_TIME_LIMITS.1)
                                .speed(0.2)
                                .fixed_decimals(1)
                                .suffix(" s"),
                        );
                        ui.end_row();
                    }
                });
            });
        });
    });
}

/// Right column for a v1 servo: what is not there yet.
pub fn monitor_note(ui: &mut egui::Ui) {
    group_box(ui, "v1 servo", None, |ui| {
        ui.label("Position control, live readings and firmware updates are for v2 (MK2) servos only so far.");
        ui.label("For a v1 servo every setting of the stock v1 program can be read and changed in the left column.");
    });
}
