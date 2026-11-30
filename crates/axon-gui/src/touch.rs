//! Typing on a phone. egui cannot open Android's keyboard, so tapping a text box or a number opens a system dialog with the
//! keyboard instead, and the answer is put back. On the desktop these do nothing (the normal widgets already work).

use eframe::egui::{self, emath::Numeric};

/// Call right after adding a text box. `title` names it in the dialog.
#[allow(unused_variables)]
pub fn tap_text(response: &egui::Response, text: &mut String, title: &str, multiline: bool) {
    #[cfg(target_os = "android")]
    if response.has_focus() {
        response.surrender_focus();
        if let Some(new) = crate::platform::prompt_text(title, text, multiline, false) {
            *text = new;
        }
    }
}

/// Call right after adding a `DragValue`: tapping it asks for the number in a dialog (the value is kept inside `min..=max`).
#[allow(unused_variables)]
pub fn tap_number<N: Numeric>(response: &egui::Response, value: &mut N, min: f64, max: f64, title: &str) {
    #[cfg(target_os = "android")]
    if response.has_focus() {
        response.surrender_focus();
        let current = value.to_f64();
        if let Some(text) = crate::platform::prompt_text(title, &format!("{current}"), false, true) {
            if let Ok(v) = text.trim().replace(',', ".").parse::<f64>() {
                *value = N::from_f64(v.clamp(min, max));
            }
        }
    }
}

/// The drag speed of a `DragValue`. On a phone dragging is turned off (speed 0): a finger that starts a scroll on a number
/// must not change it. Tapping the number types it instead (see [`tap_number`]).
pub fn drag_speed(desktop: f64) -> f64 {
    if cfg!(target_os = "android") {
        0.0
    } else {
        desktop
    }
}
