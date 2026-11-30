//! The window for a v1 servo (the older Axon servos, their own programmer): the settings of the stock v1 window, except
//! the input signal range (Standard / Narrow Band / SANWA SSR), which is left exactly as the servo has it.
//! Write sends the servo's whole settings block back with only the changed settings re-encoded; every other byte keeps
//! the value it was read with. See `axon_core::v1::V1Settings` for where each value lives and how it is encoded.

use axon_core::config::{ConfigBlock, RANGE_MAX, RANGE_MIN};
use axon_core::settings::NEUTRAL_LIMIT;
use axon_core::v1::{
    AgfBlock, AgfSettings, AGF_SENSITIVITY_LIMITS, V1Block, V1CrSettings, V1Identity, V1Kind, V1LosePpm, V1Sensitivity, V1Settings, DAMPING_LIMITS,
    LEVEL_POWER_LIMITS, LEVEL_TIME_LIMITS, MAX_POWER_LIMITS, NEUTRAL_LIMITS, RANGE_LIMITS,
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
    /// An AGFRC servo: then `block`, `base` and `edits` are `None` and these three are used.
    pub agf: Option<AgfBlock>,
    pub agf_base: Option<AgfSettings>,
    pub agf_edits: Option<AgfSettings>,
    /// A servo with the CR Mode firmware: `block` is set as for any Axon servo, but only these three settings are shown and written.
    pub cr_base: Option<V1CrSettings>,
    pub cr_edits: Option<V1CrSettings>,
}

impl Default for V1State {
    fn default() -> Self {
        Self { block: None, base: None, edits: None, version: "-".into(), agf: None, agf_base: None, agf_edits: None, cr_base: None, cr_edits: None }
    }
}

impl V1State {
    pub fn load(&mut self, identity: V1Identity, block: V1Block) {
        let s = V1Settings::from_block(&block);
        self.edits = Some(s);
        self.base = Some(s);
        self.version = identity.firmware();
        let cr = (identity.kind() == V1Kind::AxonCr).then(|| V1CrSettings::from_block(&block));
        self.cr_base = cr;
        self.cr_edits = cr;
        self.block = Some(block);
    }

    /// An AGFRC servo.
    pub fn load_agf(&mut self, identity: V1Identity, block: AgfBlock) {
        *self = V1State::default();
        self.version = identity.version();
        let s = AgfSettings::from_block(&block);
        self.agf_base = Some(s.clone());
        self.agf_edits = Some(s);
        self.agf = Some(block);
    }

    /// The AGFRC block to write: as read, with only the changed settings re-encoded. `None` for an Axon v1 servo.
    pub fn agf_block_to_write(&self) -> Option<AgfBlock> {
        Some(self.agf_edits.as_ref()?.apply(self.agf.as_ref()?, self.agf_base.as_ref()?))
    }

    pub fn clear(&mut self) {
        *self = V1State::default();
    }

    /// Number of settings changed and not written yet.
    pub fn changes(&self) -> usize {
        if let (Some(e), Some(b)) = (&self.agf_edits, &self.agf_base) {
            return e.changed(b);
        }
        if let (Some(e), Some(b)) = (&self.cr_edits, &self.cr_base) {
            return e.changed(b);
        }
        match (&self.edits, &self.base) {
            (Some(e), Some(b)) => e.changed(b),
            _ => 0,
        }
    }

    /// The block to write: as read, with only the changed settings re-encoded.
    pub fn block_to_write(&self) -> Option<V1Block> {
        if let (Some(e), Some(b)) = (&self.cr_edits, &self.cr_base) {
            return Some(e.apply(self.block.as_ref()?, b));
        }
        Some(self.edits.as_ref()?.apply(self.block.as_ref()?, self.base.as_ref()?))
    }

    pub fn revert(&mut self) {
        self.edits = self.base;
        self.cr_edits = self.cr_base;
        self.agf_edits = self.agf_base.clone();
    }
}

/// Left column for a servo behind the v1 programmer: an Axon v1 servo (editable) or an AGFRC servo (read only).
pub fn settings_panel(ui: &mut egui::Ui, st: &mut V1State, editable: bool) {
    if st.agf.is_some() {
        agf_panel(ui, st, editable);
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
    if let (Some(cb), Some(c)) = (st.cr_base, st.cr_edits.as_mut()) {
        cr_panel(ui, &cb, c, editable);
        return;
    }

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
                        let r = ui.add(
                            egui::DragValue::new(&mut s.levels[i].power_pct)
                                .range(LEVEL_POWER_LIMITS.0..=LEVEL_POWER_LIMITS.1)
                                .speed(crate::touch::drag_speed(0.1))
                                .fixed_decimals(1)
                                .suffix(" %"),
                        );
                        crate::touch::tap_number(&r, &mut s.levels[i].power_pct, (LEVEL_POWER_LIMITS.0) as f64, (LEVEL_POWER_LIMITS.1) as f64, "Value");
                        let r = ui.add(
                            egui::DragValue::new(&mut s.levels[i].time_s)
                                .range(LEVEL_TIME_LIMITS.0..=LEVEL_TIME_LIMITS.1)
                                .speed(crate::touch::drag_speed(0.2))
                                .fixed_decimals(1)
                                .suffix(" s"),
                        );
                        crate::touch::tap_number(&r, &mut s.levels[i].time_s, (LEVEL_TIME_LIMITS.0) as f64, (LEVEL_TIME_LIMITS.1) as f64, "Value");
                        ui.end_row();
                    }
                });
            });
        });
    });
}

const HELP_CR: &str = "CR Mode servo (continuous rotation). The stock v1 program offers only these three settings for it, so only these are shown. A * marks a setting you changed that is not written yet. Write changes only the bytes of the marked settings.";

/// A servo with the CR Mode firmware: PWM Power, ProPTL and Inversion, as in the stock v1 program.
fn cr_panel(ui: &mut egui::Ui, base: &V1CrSettings, s: &mut V1CrSettings, editable: bool) {
    group_box(ui, "Settings (v1, CR Mode)", Some(HELP_CR), |ui| {
        ui.add_enabled_ui(editable, |ui| {
            egui::Grid::new("v1_cr_settings").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
                field_label(ui, "Max power", s.max_power != base.max_power);
                ui.add(
                    egui::Slider::new(&mut s.max_power, MAX_POWER_LIMITS.0..=MAX_POWER_LIMITS.1)
                        .custom_formatter(|v, _| format!("{:.1} %", v * 100.0 / 255.0))
                        .custom_parser(|t| t.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|pct| (pct * 255.0 / 100.0).round())),
                );
                ui.end_row();

                field_label(ui, "ProPTL", s.ptl != base.ptl);
                ui.add(
                    egui::Slider::new(&mut s.ptl, 0..=255)
                        .custom_formatter(|v, _| format!("{:.1} s", v / 10.0))
                        .custom_parser(|t| t.trim().trim_end_matches('s').trim().parse::<f64>().ok().map(|sec| (sec * 10.0).round())),
                );
                ui.end_row();

                field_label(ui, "Inversion", s.inversion != base.inversion);
                ui.checkbox(&mut s.inversion, "On");
                ui.end_row();
            });
        });
    });
}

const HELP_AGF: &str = "AGFRC servo, decoded as the AGF programmer software does it. A * marks a setting you changed that is not written yet. Write sends the 24 settings bytes the AGF program writes, with only the settings marked * re-encoded, then reads them back and checks them.";

/// An AGFRC servo: the settings of the AGF program's window for it.
fn agf_panel(ui: &mut egui::Ui, st: &mut V1State, editable: bool) {
    let name = st.agf.as_ref().map(|b| b.name()).filter(|n| !n.is_empty()).unwrap_or_else(|| "-".into());
    group_box(ui, "Servo (AGFRC)", None, |ui| {
        egui::Grid::new("agf_identity").num_columns(4).spacing([16.0, 2.0]).show(ui, |ui| {
            ui.label("Name");
            ui.strong(&name);
            ui.label("Version");
            ui.strong(&st.version);
            ui.end_row();
        });
    });
    let (Some(base), Some(s)) = (st.agf_base.clone(), st.agf_edits.as_mut()) else { return };
    let (b, c) = (&base.common, &mut s.common);
    group_box(ui, "Settings (AGFRC)", Some(HELP_AGF), |ui| {
        ui.add_enabled_ui(editable, |ui| {
            egui::Grid::new("agf_settings").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
                field_label(ui, "Sensitivity", s.sensitivity != base.sensitivity);
                ui.add(egui::Slider::new(&mut s.sensitivity, AGF_SENSITIVITY_LIMITS.0..=AGF_SENSITIVITY_LIMITS.1));
                ui.end_row();

                field_label(ui, "Damping factor", c.damping != b.damping);
                ui.add(egui::Slider::new(&mut c.damping, 50.0..=255.0).fixed_decimals(0));
                ui.end_row();

                field_label(ui, "PWM power", c.pwm_power != b.pwm_power);
                ui.add(egui::Slider::new(&mut c.pwm_power, 0.0..=100.0).fixed_decimals(1).suffix(" %"));
                ui.end_row();

                field_label(ui, "Soft start", c.soft_start != b.soft_start);
                let text = c.soft_start.map(|l| format!("Level {l}")).unwrap_or_else(|| "?".into());
                egui::ComboBox::from_id_salt("agf_soft").selected_text(text).show_ui(ui, |ui| {
                    for l in 1..=11u8 {
                        ui.selectable_value(&mut c.soft_start, Some(l), format!("Level {l}"));
                    }
                });
                ui.end_row();

                field_label(ui, "Range left", c.left_range != b.left_range);
                ui.add(egui::Slider::new(&mut c.left_range, RANGE_MIN as f32..=RANGE_MAX as f32).fixed_decimals(0));
                ui.end_row();

                field_label(ui, "Range right", c.right_range != b.right_range);
                ui.add(egui::Slider::new(&mut c.right_range, RANGE_MIN as f32..=RANGE_MAX as f32).fixed_decimals(0));
                ui.end_row();

                field_label(ui, "Neutral", c.neutral != b.neutral);
                ui.add(egui::Slider::new(&mut c.neutral, -NEUTRAL_LIMIT..=NEUTRAL_LIMIT).fixed_decimals(0));
                ui.end_row();

                field_label(ui, "Signal", c.signal_type != b.signal_type);
                let text = c.signal_type.map(|t| t.label()).unwrap_or("?");
                egui::ComboBox::from_id_salt("agf_signal").selected_text(text).show_ui(ui, |ui| {
                    for t in axon_core::SignalType::ALL {
                        ui.selectable_value(&mut c.signal_type, Some(t), t.label());
                    }
                });
                ui.end_row();

                field_label(ui, "Lose PPM", c.lose_signal != b.lose_signal);
                let text = c.lose_signal.map(|l| l.label()).unwrap_or("?");
                egui::ComboBox::from_id_salt("agf_lose").selected_text(text).show_ui(ui, |ui| {
                    for l in axon_core::LoseSignal::ALL {
                        ui.selectable_value(&mut c.lose_signal, Some(l), l.label());
                    }
                });
                ui.end_row();

                field_label(ui, "Inversion", c.inversion != b.inversion);
                ui.checkbox(&mut c.inversion, "On");
                ui.end_row();
            });
        });
    });
    group_box(ui, "Over Load protection (AGFRC)", None, |ui| {
        ui.add_enabled_ui(editable, |ui| {
            egui::Grid::new("agf_levels").num_columns(3).spacing([12.0, 3.0]).show(ui, |ui| {
                for i in 0..3 {
                    let changed = c.over_load_percent[i] != b.over_load_percent[i] || c.over_load_seconds[i] != b.over_load_seconds[i];
                    field_label(ui, &format!("Level {}", i + 1), changed);
                    let r = ui.add(
                        egui::DragValue::new(&mut c.over_load_percent[i])
                            .range(ConfigBlock::OVER_LOAD_PERCENT_MIN as f32..=ConfigBlock::OVER_LOAD_PERCENT_MAX as f32)
                            .speed(crate::touch::drag_speed(1.0))
                            .fixed_decimals(0)
                            .suffix(" %"),
                    );
                    crate::touch::tap_number(&r, &mut c.over_load_percent[i], (ConfigBlock::OVER_LOAD_PERCENT_MIN as f32) as f64, (ConfigBlock::OVER_LOAD_PERCENT_MAX as f32) as f64, "Value");
                    let r = ui.add(
                        egui::DragValue::new(&mut c.over_load_seconds[i])
                            .range(ConfigBlock::OVER_LOAD_SECONDS_MIN as f32..=ConfigBlock::OVER_LOAD_SECONDS_MAX as f32)
                            .speed(crate::touch::drag_speed(0.1))
                            .fixed_decimals(1)
                            .suffix(" s"),
                    );
                    crate::touch::tap_number(&r, &mut c.over_load_seconds[i], (ConfigBlock::OVER_LOAD_SECONDS_MIN as f32) as f64, (ConfigBlock::OVER_LOAD_SECONDS_MAX as f32) as f64, "Value");
                    ui.end_row();
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use axon_core::frame::from_hex;
    use axon_core::v1::PROBED_AGF_BLOCK_HEX;
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;

    /// An AGFRC servo shows the AGF program's values; an edit changes only its own byte in the block to write.
    #[test]
    fn an_agfrc_servo_is_shown_and_edited() {
        let mut st = V1State::default();
        let block = AgfBlock::new(&from_hex(PROBED_AGF_BLOCK_HEX).unwrap()).unwrap();
        st.load_agf(V1Identity { raw: [0x33, 0x32, 0x01, 0x02] }, block.clone());
        assert_eq!(st.changes(), 0);
        assert_eq!(st.agf_block_to_write().unwrap(), block, "unchanged: written back as read");
        assert!(st.block_to_write().is_none(), "not an Axon v1 block");

        st.agf_edits.as_mut().unwrap().common.soft_start = Some(3);
        assert_eq!(st.changes(), 1);
        let w = st.agf_block_to_write().unwrap();
        assert_eq!(w.bytes()[0x0A], 3);
        st.revert();
        assert_eq!(st.changes(), 0);

        let mut harness = Harness::new_ui(move |ui| settings_panel(ui, &mut st, true));
        harness.run();
        // plain labels (the values in sliders and drop-downs are checked through the state above)
        for text in ["A50BHLW", "33320102", "Sensitivity", "Soft start", "Range left", "Lose PPM"] {
            assert!(harness.query_by_label(text).is_some(), "{text} is not shown");
        }
    }

    /// A CR Mode servo (identity type 04, read from a real Mini) shows only what the stock v1 program shows for it: Max power,
    /// ProPTL and Inversion. An edit changes only its own byte in the block to write.
    #[test]
    fn a_cr_mode_servo_shows_only_power_ptl_and_inversion() {
        let hex = "3bd00bf624210003000a00bafa0000dc0cdcdcdc050505050a002d002d002d000000000001a30001c201c201c20000001e08160000a01e805040782420000000534133332a2a2a2a0000000000000000000000000000000000000000000000";
        let raw = from_hex(hex).unwrap();
        let block = V1Block::new(&raw).unwrap();
        let mut st = V1State::default();
        st.load(V1Identity { raw: [0x04, 0x02, 0x01, 0x08] }, block.clone());
        // the values the stock window showed for this servo: PWM Power 86.3 %, ProPTL 3.0 s, Inversion on
        let cr = st.cr_edits.unwrap();
        assert_eq!((cr.max_power, cr.ptl, cr.inversion), (220, 30, true));
        assert_eq!(st.changes(), 0);
        // an edit of ProPTL changes byte 0x36 and nothing else
        st.cr_edits.as_mut().unwrap().ptl = 50;
        assert_eq!(st.changes(), 1);
        let w = st.block_to_write().unwrap();
        let diff: Vec<usize> = (0..raw.len()).filter(|&i| w.bytes()[i] != raw[i]).collect();
        assert_eq!(diff, vec![0x36]);
        assert_eq!(w.bytes()[0x36], 50);
        st.revert();
        assert_eq!(st.changes(), 0);

        let mut harness = Harness::new_ui(move |ui| settings_panel(ui, &mut st, true));
        harness.run();
        for text in ["Max power", "ProPTL", "Inversion"] {
            assert!(harness.query_by_label(text).is_some(), "{text} is not shown");
        }
        for text in ["Sensitivity", "Range", "Middle position", "Damping factor", "Lose PPM", "Soft start"] {
            assert!(harness.query_by_label(text).is_none(), "{text} must not be shown for a CR servo");
        }
    }
}
