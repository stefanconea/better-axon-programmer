//! The window for a v1 servo (the older Axon servos, their own programmer): the settings of the stock v1 window, except
//! the input signal range (Standard / Narrow Band / SANWA SSR), which is left exactly as the servo has it.
//! Write sends the servo's whole settings block back with only the changed settings re-encoded; every other byte keeps
//! the value it was read with. See `axon_core::v1::V1Settings` for where each value lives and how it is encoded.

use axon_core::v1::{
    AgfBlock, V1Block, V1Identity, V1LosePpm, V1Sensitivity, V1Settings, DAMPING_LIMITS, LEVEL_POWER_LIMITS,
    LEVEL_TIME_LIMITS, MAX_POWER_LIMITS, NEUTRAL_LIMITS, RANGE_LIMITS,
};
use eframe::egui::{self, RichText};

use crate::field_label;
use crate::theme::group_box;

const HELP_V1: &str = "v1 servo. A * marks a setting you changed that is not written yet. Write re-encodes only the settings marked *; every other byte of the servo's settings is sent back exactly as it was read.";
const HELP_OVERLOAD: &str = "Over Load protection: after each level's time under load the servo limits its power to that level's percentage.";

pub struct V1State {
    pub block: Option<V1Block>,
    pub base: Option<V1Settings>,
    pub edits: Option<V1Settings>,
    pub version: String,
    /// An AGFRC servo (read only): then `block`, `base` and `edits` are `None`.
    pub agf: Option<AgfBlock>,
}

impl Default for V1State {
    fn default() -> Self {
        Self { block: None, base: None, edits: None, version: "-".into(), agf: None }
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

    /// An AGFRC servo: shown read only, nothing can be changed or written.
    pub fn load_agf(&mut self, identity: V1Identity, block: AgfBlock) {
        *self = V1State::default();
        self.version = identity.version();
        self.agf = Some(block);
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

/// Left column for a servo behind the v1 programmer: an Axon v1 servo (editable) or an AGFRC servo (read only).
pub fn settings_panel(ui: &mut egui::Ui, st: &mut V1State, editable: bool) {
    if let Some(agf) = &st.agf {
        agf_panel(ui, agf, &st.version);
        return;
    }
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
                // stored as 100..=255; shown and typed as a percentage of 255, like the stock window's "PWM Power: n %"
                ui.add(
                    egui::Slider::new(&mut s.max_power, MAX_POWER_LIMITS.0..=MAX_POWER_LIMITS.1)
                        .custom_formatter(|v, _| format!("{:.1} %", v * 100.0 / 255.0))
                        .custom_parser(|t| t.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|pct| (pct * 255.0 / 100.0).round())),
                );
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

const HELP_AGF: &str = "AGFRC servo, decoded as the AGF programmer software reads it. Read only: this app does not write AGFRC servos yet (the AGF software's own write still has to be confirmed on the wire).";

/// An AGFRC servo, read only: the AGF program's view of its 43-byte block.
fn agf_panel(ui: &mut egui::Ui, agf: &AgfBlock, version: &str) {
    group_box(ui, "Servo (AGFRC)", None, |ui| {
        egui::Grid::new("agf_identity").num_columns(4).spacing([16.0, 2.0]).show(ui, |ui| {
            ui.label("Name");
            let n = agf.name();
            ui.strong(if n.is_empty() { "-".to_string() } else { n });
            ui.label("Version");
            ui.strong(version);
            ui.end_row();
        });
    });
    let s = axon_core::EditableSettings::from_block(&agf.as_v2());
    group_box(ui, "Settings (AGFRC, read only)", Some(HELP_AGF), |ui| {
        egui::Grid::new("agf_settings").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
            let mut row = |name: &str, value: String| {
                ui.label(name);
                ui.label(value);
                ui.end_row();
            };
            row("Sensitivity", agf.sensitivity().to_string());
            row("Damping factor", format!("{:.0}", s.damping));
            row("PWM power", format!("{:.1} %", s.pwm_power));
            row("Soft start", s.soft_start.map(|l| format!("Level {l}")).unwrap_or_else(|| "?".into()));
            row("Range left / right", format!("{:.0} / {:.0}", s.left_range, s.right_range));
            row("Neutral", format!("{:+.0}", s.neutral));
            row("Signal", s.signal_type.map(|t| t.label().to_string()).unwrap_or_else(|| "?".into()));
            row("Lose PPM", s.lose_signal.map(|l| l.label().to_string()).unwrap_or_else(|| "?".into()));
            row("Inversion", if s.inversion { "On".into() } else { "Off".into() });
            for i in 0..3 {
                row(&format!("Over Load level {}", i + 1), format!("{:.0} % after {:.1} s", s.over_load_percent[i], s.over_load_seconds[i]));
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use axon_core::frame::from_hex;
    use axon_core::v1::PROBED_AGF_BLOCK_HEX;
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;

    /// An AGFRC servo is shown read only with the AGF program's values, and nothing can be written.
    #[test]
    fn an_agfrc_servo_is_shown_read_only() {
        let mut st = V1State::default();
        let block = AgfBlock::new(&from_hex(PROBED_AGF_BLOCK_HEX).unwrap()).unwrap();
        st.load_agf(V1Identity { raw: [0x33, 0x32, 0x01, 0x02] }, block);
        assert_eq!(st.changes(), 0);
        assert!(st.block_to_write().is_none(), "no write for an AGFRC servo");

        let mut harness = Harness::new_ui(move |ui| settings_panel(ui, &mut st, true));
        harness.run();
        for text in ["A50BHLW", "33320102", "28", "Level 8", "140", "94.1 %", "130 / 130", "Go Neutral Position", "79 % after 4.0 s"] {
            assert!(harness.query_by_label(text).is_some(), "{text} is not shown");
        }
    }
}
