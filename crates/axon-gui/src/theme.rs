//! The look of the program: a plain, flat, light desktop-tool style. Grey window, white entry fields, square corners,
//! one-pixel borders, no animation. Colour is used only to mean something: orange text marks a setting that has been
//! changed but not yet written, red marks a special or dangerous state.

use eframe::egui::{self, vec2, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle};

/// A setting that was changed in the window and not yet written to the servo. Always shown together with a "*".
pub const CHANGED: Color32 = Color32::from_rgb(0xA8, 0x55, 0x00);
/// Special or dangerous states (moves the servo, special signal types, failure).
pub const DANGER: Color32 = Color32::from_rgb(0xC0, 0x28, 0x28);

const WINDOW: Color32 = Color32::from_rgb(0xEC, 0xEC, 0xEC);
const BUTTON: Color32 = Color32::from_rgb(0xE1, 0xE1, 0xE1);
const BUTTON_HOVER: Color32 = Color32::from_rgb(0xD2, 0xE3, 0xF6);
const BUTTON_DOWN: Color32 = Color32::from_rgb(0xB8, 0xD0, 0xEE);
const BORDER: Color32 = Color32::from_rgb(0x8A, 0x8A, 0x8A);
const SOFT_BORDER: Color32 = Color32::from_rgb(0xA8, 0xA8, 0xA8);
const SELECTION: Color32 = Color32::from_rgb(0x31, 0x6A, 0xC5);

/// The window background, also used to clear the frame so no black shows between panels.
pub fn clear_color() -> [f32; 4] {
    WINDOW.to_normalized_gamma_f32()
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light);
    let square = CornerRadius::same(2);

    let mut v = egui::Visuals::light();
    v.panel_fill = WINDOW;
    v.window_fill = WINDOW;
    v.extreme_bg_color = Color32::WHITE; // entry fields, slider tracks
    v.faint_bg_color = Color32::from_rgb(0xE2, 0xE2, 0xE2);
    v.window_corner_radius = square;
    v.menu_corner_radius = square;
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow::NONE;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.selection.bg_fill = SELECTION;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);

    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, SOFT_BORDER);
    v.widgets.noninteractive.corner_radius = square;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = square;
        w.bg_stroke = Stroke::new(1.0, BORDER);
        w.expansion = 0.0;
    }
    v.widgets.inactive.weak_bg_fill = BUTTON;
    v.widgets.inactive.bg_fill = Color32::from_rgb(0xCC, 0xCC, 0xCC); // slider rails, check boxes: visible on the grey window
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.5 };
    v.widgets.hovered.weak_bg_fill = BUTTON_HOVER;
    v.widgets.hovered.bg_fill = BUTTON_HOVER;
    v.widgets.active.weak_bg_fill = BUTTON_DOWN;
    v.widgets.active.bg_fill = BUTTON_DOWN;
    v.widgets.open.weak_bg_fill = BUTTON_DOWN;
    ctx.set_visuals_of(egui::Theme::Light, v);

    ctx.style_mut_of(egui::Theme::Light, |s| {
        s.animation_time = 0.0;
        // Scroll bars stay visible (a classic tool does not hide them), so it is clear a section can be scrolled.
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        s.spacing.item_spacing = vec2(6.0, 5.0);
        s.spacing.button_padding = vec2(9.0, 3.0);
        s.spacing.interact_size = vec2(24.0, 22.0);
        s.spacing.slider_width = 150.0;
        s.spacing.menu_margin = Margin::same(4);
        s.spacing.window_margin = Margin::same(10);
        s.text_styles.insert(TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(13.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(11.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace));
        s.text_styles.insert(TextStyle::Heading, FontId::new(15.0, FontFamily::Proportional));
    });
}

/// A titled box like the group boxes of classic dialogs: a thin border with the title sitting in the top edge.
/// With `help`, a small "?" sits in the top-right of the border; hovering it shows the text.
pub fn group_box<R>(ui: &mut egui::Ui, title: &str, help: Option<&str>, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let font = TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let galley = ui.painter().layout_no_wrap(title.to_owned(), font, color);
    let half = galley.size().y / 2.0;

    ui.add_space(half);
    let frame = egui::Frame::new()
        .stroke(Stroke::new(1.0, SOFT_BORDER))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin { left: 9, right: 9, top: (half + 5.0) as i8, bottom: 8 });
    let out = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });

    // The title is painted over the top border, on a patch of window colour.
    let pos = out.response.rect.left_top() + vec2(9.0, -half);
    let patch = egui::Rect::from_min_size(pos, galley.size()).expand2(vec2(4.0, 0.0));
    ui.painter().rect_filled(patch, CornerRadius::ZERO, ui.visuals().panel_fill);
    ui.painter().galley(pos, galley, color);

    if let Some(text) = help {
        let frame_rect = out.response.rect;
        let rect = egui::Rect::from_center_size(egui::pos2(frame_rect.right() - 18.0, frame_rect.top()), vec2(16.0, 16.0));
        let response = ui.interact(rect, ui.id().with(("help", title)), egui::Sense::hover());
        let ink = if response.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().text_color() };
        ui.painter().rect_filled(rect.expand(2.0), CornerRadius::ZERO, ui.visuals().panel_fill);
        ui.painter().circle_stroke(rect.center(), 6.5, Stroke::new(1.0, ink));
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "?", egui::FontId::proportional(11.0), ink);
        response.on_hover_cursor(egui::CursorIcon::Help).on_hover_ui(|ui| {
            ui.set_max_width(320.0);
            ui.label(text);
        });
    }
    ui.add_space(4.0);
    out.inner
}
