//! The window for a v1 servo (the older Axon servos, their own programmer). Only Sensitivity and Soft Start can be
//! changed so far; every other byte of the v1 settings block is written back exactly as it was read. See
//! `axon_core::v1` for where each value comes from.

use axon_core::v1::{V1Block, V1Edits, V1Identity, V1Sensitivity};
use eframe::egui::{self, RichText};

use crate::field_label;
use crate::theme::group_box;

const HELP_V1: &str = "v1 servo: only Sensitivity and Soft Start can be changed here so far. Write sends the servo's whole settings block back, with every other value exactly as it was read.";

pub struct V1State {
    pub block: Option<V1Block>,
    pub base: Option<V1Edits>,
    pub edits: V1Edits,
    pub version: String,
}

impl Default for V1State {
    fn default() -> Self {
        Self { block: None, base: None, edits: V1Edits { sensitivity: V1Sensitivity::UltraHigh, soft_start: false }, version: "-".into() }
    }
}

impl V1State {
    pub fn load(&mut self, identity: V1Identity, block: V1Block) {
        let e = V1Edits::from_block(&block);
        self.edits = e;
        self.base = Some(e);
        self.version = identity.version();
        self.block = Some(block);
    }

    pub fn clear(&mut self) {
        *self = V1State::default();
    }

    /// Number of settings changed and not written yet.
    pub fn changes(&self) -> usize {
        self.base.map(|b| self.edits.changed(&b)).unwrap_or(0)
    }

    /// The block to write: as read, with only the changed settings applied.
    pub fn block_to_write(&self) -> Option<V1Block> {
        Some(self.edits.apply(self.block.as_ref()?, self.base.as_ref()?))
    }

    pub fn revert(&mut self) {
        if let Some(b) = self.base {
            self.edits = b;
        }
    }
}

/// Left column for a v1 servo: identity and the two editable settings.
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

    group_box(ui, "Settings (v1)", Some(HELP_V1), |ui| {
        let Some(base) = st.base else {
            ui.label(RichText::new("Waiting for a v1 servo...").italics());
            return;
        };
        ui.add_enabled_ui(editable, |ui| {
            egui::Grid::new("v1_settings").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
                field_label(ui, "Sensitivity", st.edits.sensitivity != base.sensitivity);
                egui::ComboBox::from_id_salt("v1_sensitivity").selected_text(st.edits.sensitivity.label()).show_ui(ui, |ui| {
                    for s in V1Sensitivity::ALL {
                        ui.selectable_value(&mut st.edits.sensitivity, s, s.label());
                    }
                });
                ui.end_row();

                field_label(ui, "Soft start", st.edits.soft_start != base.soft_start);
                ui.checkbox(&mut st.edits.soft_start, "On");
                ui.end_row();

                ui.label("Inversion");
                let inv = st.block.as_ref().map(|b| b.inversion()).unwrap_or(false);
                ui.label(if inv { "On (read only)" } else { "Off (read only)" });
                ui.end_row();
            });
        });
    });
}

/// Right column for a v1 servo: what is not there yet.
pub fn monitor_note(ui: &mut egui::Ui) {
    group_box(ui, "v1 servo", None, |ui| {
        ui.label("Travel, position control, live readings and firmware updates are for v2 (MK2) servos only so far.");
        ui.label("For a v1 servo you can read it and change Sensitivity and Soft Start.");
    });
}
