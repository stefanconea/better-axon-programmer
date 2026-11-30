//! The look of the program: a plain, flat desktop-tool style in a light and a dark variant. Grey window, entry fields,
//! square corners, one-pixel borders, no animation. Colour is used only to mean something: orange text marks a setting
//! that has been changed but not yet written, red marks a special or dangerous state.

use eframe::egui::{self, vec2, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Theme, ThemePreference};

/// Fill of the red toggle buttons and other "special or dangerous" controls (white text on top, in both themes).
pub const DANGER: Color32 = Color32::from_rgb(0xC0, 0x28, 0x28);

/// A setting that was changed in the window and not yet written to the servo. Always shown together with a "*".
pub fn changed_color(dark: bool) -> Color32 {
    if dark { Color32::from_rgb(0xF0, 0xA0, 0x40) } else { Color32::from_rgb(0xA2, 0x51, 0x00) }
}

/// Red text for special or dangerous states (moves the servo, a failed update).
pub fn danger_text(dark: bool) -> Color32 {
    if dark { Color32::from_rgb(0xFF, 0x70, 0x70) } else { DANGER }
}

struct Palette {
    window: Color32,
    button: Color32,
    button_hover: Color32,
    button_down: Color32,
    border: Color32,
    soft_border: Color32,
    selection: Color32,
    /// Slider rails and check boxes.
    rail: Color32,
    /// Entry fields and the empty part of bars.
    entry: Color32,
    faint: Color32,
    text: Color32,
    text_strong: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

const LIGHT: Palette = Palette {
    window: rgb(0xEC, 0xEC, 0xEC),
    button: rgb(0xE1, 0xE1, 0xE1),
    button_hover: rgb(0xD2, 0xE3, 0xF6),
    button_down: rgb(0xB8, 0xD0, 0xEE),
    border: rgb(0x8A, 0x8A, 0x8A),
    soft_border: rgb(0xA8, 0xA8, 0xA8),
    selection: rgb(0x31, 0x6A, 0xC5),
    rail: rgb(0xCC, 0xCC, 0xCC),
    entry: rgb(0xFF, 0xFF, 0xFF),
    faint: rgb(0xE2, 0xE2, 0xE2),
    text: rgb(0x3C, 0x3C, 0x3C),
    text_strong: rgb(0x00, 0x00, 0x00),
};

const DARK: Palette = Palette {
    window: rgb(0x2B, 0x2B, 0x2B),
    button: rgb(0x3E, 0x3E, 0x3E),
    button_hover: rgb(0x4A, 0x6A, 0x94),
    button_down: rgb(0x3C, 0x5A, 0x82),
    border: rgb(0x80, 0x80, 0x80),
    soft_border: rgb(0x5E, 0x5E, 0x5E),
    selection: rgb(0x3A, 0x6E, 0xA5),
    rail: rgb(0x55, 0x55, 0x55),
    entry: rgb(0x1E, 0x1E, 0x1E),
    faint: rgb(0x33, 0x33, 0x33),
    text: rgb(0xDA, 0xDA, 0xDA),
    text_strong: rgb(0xFF, 0xFF, 0xFF),
};

/// The window background of the theme in use, also used to clear the frame so nothing else shows between panels.
pub fn clear_color(visuals: &egui::Visuals) -> [f32; 4] {
    visuals.panel_fill.to_normalized_gamma_f32()
}

fn visuals(dark: bool) -> egui::Visuals {
    let p = if dark { &DARK } else { &LIGHT };
    let square = CornerRadius::same(2);
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.window;
    v.window_fill = p.window;
    v.extreme_bg_color = p.entry;
    v.faint_bg_color = p.faint;
    v.window_corner_radius = square;
    v.menu_corner_radius = square;
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow::NONE;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.selection.bg_fill = p.selection;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.5 };

    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.soft_border);
    v.widgets.noninteractive.corner_radius = square;
    v.widgets.noninteractive.fg_stroke.color = p.text;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = square;
        w.bg_stroke = Stroke::new(1.0, p.border);
        w.expansion = 0.0;
    }
    v.widgets.inactive.fg_stroke.color = p.text;
    v.widgets.open.fg_stroke.color = p.text;
    v.widgets.hovered.fg_stroke.color = p.text_strong;
    v.widgets.active.fg_stroke.color = p.text_strong;
    v.widgets.inactive.weak_bg_fill = p.button;
    v.widgets.inactive.bg_fill = p.rail;
    v.widgets.hovered.weak_bg_fill = p.button_hover;
    v.widgets.hovered.bg_fill = p.button_hover;
    v.widgets.active.weak_bg_fill = p.button_down;
    v.widgets.active.bg_fill = p.button_down;
    v.widgets.open.weak_bg_fill = p.button_down;
    v
}

fn tweak_style(s: &mut egui::Style) {
    s.animation_time = 0.0;
    s.interaction.tooltip_delay = 0.2;
    // Scroll bars stay visible (a classic tool does not hide them), so it is clear a section can be scrolled.
    s.spacing.scroll = egui::style::ScrollStyle::solid();
    s.spacing.item_spacing = vec2(5.0, 3.0);
    s.spacing.button_padding = vec2(7.0, 1.0);
    s.spacing.interact_size = vec2(22.0, 19.0);
    s.spacing.slider_width = 120.0;
    s.spacing.menu_margin = Margin::same(4);
    s.spacing.window_margin = Margin::same(8);
    s.text_styles.insert(TextStyle::Body, FontId::new(12.0, FontFamily::Proportional));
    s.text_styles.insert(TextStyle::Button, FontId::new(12.0, FontFamily::Proportional));
    s.text_styles.insert(TextStyle::Small, FontId::new(10.0, FontFamily::Proportional));
    s.text_styles.insert(TextStyle::Monospace, FontId::new(11.0, FontFamily::Monospace));
    s.text_styles.insert(TextStyle::Heading, FontId::new(14.0, FontFamily::Proportional));
}

/// Installs the light and the dark look. Which one is shown follows the user's choice (see `appearance_picker`).
pub fn apply(ctx: &egui::Context) {
    for (theme, dark) in [(Theme::Light, false), (Theme::Dark, true)] {
        ctx.set_visuals_of(theme, visuals(dark));
        ctx.style_mut_of(theme, tweak_style);
    }
}

/// Bigger touch targets and text for a phone. Called after `apply`.
#[cfg(target_os = "android")]
pub fn touch_sizes(ctx: &egui::Context) {
    for theme in [Theme::Light, Theme::Dark] {
        ctx.style_mut_of(theme, |s| {
            s.spacing.item_spacing = vec2(8.0, 7.0);
            s.spacing.button_padding = vec2(12.0, 7.0);
            s.spacing.interact_size = vec2(36.0, 34.0);
            s.spacing.icon_width = 24.0;
            s.spacing.icon_width_inner = 14.0;
            s.spacing.scroll = egui::style::ScrollStyle::solid();
            s.spacing.scroll.bar_width = 22.0; // wide enough to grab with a finger: a swipe that starts on a slider or gauge does not scroll
            s.text_styles.insert(TextStyle::Body, FontId::new(15.0, FontFamily::Proportional));
            s.text_styles.insert(TextStyle::Button, FontId::new(15.0, FontFamily::Proportional));
            s.text_styles.insert(TextStyle::Small, FontId::new(12.0, FontFamily::Proportional));
            s.text_styles.insert(TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace));
        });
    }
}

/// The "UI" menu of the menu bar: System / Light / Dark. The choice is remembered between runs (eframe's persistence
/// keeps egui's options).
pub fn appearance_menu(ui: &mut egui::Ui) {
    fn name(p: ThemePreference) -> &'static str {
        match p {
            ThemePreference::System => "System",
            ThemePreference::Light => "Light",
            ThemePreference::Dark => "Dark",
        }
    }
    let before = ui.ctx().options(|o| o.theme_preference);
    let mut pref = before;
    ui.menu_button("UI", |ui| {
        for p in [ThemePreference::System, ThemePreference::Light, ThemePreference::Dark] {
            if ui.radio_value(&mut pref, p, name(p)).clicked() {
                ui.close_menu();
            }
        }
    });
    if pref != before {
        ui.ctx().set_theme(pref);
    }
}

const LOGO_PNG: &[u8] = include_bytes!("../assets/quantum-robotics-logo.png");

/// The Quantum Robotics logo as a texture. `None` if the embedded picture cannot be decoded: the window then simply
/// has no logo.
pub fn load_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let rgba = image::load_from_memory(LOGO_PNG).ok()?.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let picture = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture("quantum-robotics-logo", picture, egui::TextureOptions::LINEAR))
}

/// The blue of the official "blue background" logo files in Quantum Robotics' brand pack.
const BRAND_BLUE: Color32 = Color32::from_rgb(29, 66, 148);

/// The logo, small, for the end of the menu bar. The artwork (lime and light blue) is made for dark or white grounds and
/// washes out on the light grey window, so in the light theme it sits on a small plate in the brand blue, as in the
/// brand pack's blue-background variant.
pub fn logo(ui: &mut egui::Ui, texture: &egui::TextureHandle, height: f32) {
    let size = texture.size_vec2();
    let picture = egui::Image::new(texture).fit_to_exact_size(vec2(height * size.x / size.y, height)).alt_text("Quantum Robotics logo");
    let response = if ui.visuals().dark_mode {
        ui.add(picture)
    } else {
        egui::Frame::new().fill(BRAND_BLUE).corner_radius(CornerRadius::same(2)).inner_margin(Margin::symmetric(5, 2)).show(ui, |ui| ui.add(picture)).inner
    };
    response.on_hover_text("Quantum Robotics");
}

/// The logo at the right end of `ui`'s rectangle without taking any room from the widgets laid out before it (a phone: the menus
/// use nearly the whole row, the logo is drawn over the free corner).
pub fn logo_at_right(ui: &mut egui::Ui, texture: &egui::TextureHandle, height: f32) {
    let size = texture.size_vec2();
    let width = height * size.x / size.y;
    let bar = ui.max_rect();
    let rect = egui::Rect::from_min_size(egui::pos2(bar.right() - width - 4.0, bar.center().y - height / 2.0), vec2(width, height));
    if !ui.visuals().dark_mode {
        ui.painter().rect_filled(rect.expand2(vec2(4.0, 2.0)), CornerRadius::same(2), BRAND_BLUE);
    }
    let picture = egui::Image::new(texture).fit_to_exact_size(rect.size()).alt_text("Quantum Robotics logo");
    ui.put(rect, picture).on_hover_text("Quantum Robotics");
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
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin { left: 7, right: 7, top: (half + 3.0) as i8, bottom: 5 });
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
        let rect = egui::Rect::from_center_size(egui::pos2(frame_rect.right() - 20.0, frame_rect.top()), vec2(18.0, 18.0));
        let response = ui.interact(rect, ui.id().with(("help", title)), egui::Sense::click());
        let popup_id = response.id.with("popup");
        if response.clicked() {
            ui.memory_mut(|m| m.toggle_popup(popup_id));
        }
        let open = ui.memory(|m| m.is_popup_open(popup_id));
        let ink = if response.hovered() || open { ui.visuals().strong_text_color() } else { ui.visuals().text_color() };
        ui.painter().rect_filled(rect.expand(1.0), CornerRadius::ZERO, ui.visuals().panel_fill);
        ui.painter().circle_stroke(rect.center(), 7.0, Stroke::new(1.0, ink));
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "?", egui::FontId::proportional(11.0), ink);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Help: {title}")));
        // Hover shows the text; a click opens it and keeps it open until you click elsewhere.
        if open {
            egui::popup::popup_below_widget(ui, popup_id, &response, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                ui.set_max_width(320.0);
                ui.label(text);
            });
            // egui closes the popup at the end of this frame; draw one more so the text really disappears.
            if !ui.memory(|m| m.is_popup_open(popup_id)) {
                ui.ctx().request_repaint();
            }
        } else {
            response.on_hover_cursor(egui::CursorIcon::Help).on_hover_ui(|ui| {
                ui.set_max_width(320.0);
                ui.label(text);
            });
        }
    }
    ui.add_space(2.0);
    out.inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;

    /// Hovering the "?" of a group box must show its text, also inside a side panel and a scroll area as in the app.
    #[test]
    fn help_icon_shows_its_text_on_hover() {
        let mut harness = Harness::new(|ctx| {
            egui::SidePanel::left("p").exact_width(300.0).show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    group_box(ui, "Servo", None, |ui| {
                        ui.label("plain box");
                    });
                    group_box(ui, "Settings", Some("the explanation text"), |ui| {
                        ui.label("body");
                    });
                });
            });
        });
        harness.run();
        assert!(harness.query_by_label_contains("the explanation text").is_none(), "tooltip must not show before hovering");
        harness.get_by_label("Help: Settings").hover();
        for _ in 0..12 {
            harness.step();
        }
        assert!(harness.query_by_label_contains("the explanation text").is_some(), "tooltip did not appear when hovering the ? icon");
    }

    /// Clicking the "?" opens the text and it stays until the user clicks somewhere else.
    #[test]
    fn help_icon_opens_on_click_and_closes_on_click_elsewhere() {
        let mut harness = Harness::new(|ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                group_box(ui, "Settings", Some("the explanation text"), |ui| {
                    ui.label("body");
                });
                ui.label("elsewhere");
            });
        });
        harness.run();
        assert!(harness.query_by_label_contains("the explanation text").is_none());
        harness.get_by_label("Help: Settings").click();
        harness.run();
        assert!(harness.query_by_label_contains("the explanation text").is_some(), "click did not open the text");
        // a real mouse click on empty space: pointer press and release, not an accessibility action
        let spot = egui::pos2(20.0, 400.0);
        for pressed in [true, false] {
            harness.input_mut().events.push(egui::Event::PointerMoved(spot));
            harness.input_mut().events.push(egui::Event::PointerButton { pos: spot, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
            harness.step();
        }
        harness.run();
        assert!(harness.query_by_label_contains("the explanation text").is_none(), "click elsewhere did not close the text");
    }

    fn luminance(c: Color32) -> f32 {
        let lin = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    /// Every text colour must stay readable (WCAG AA, 4.5:1) on the surface it is drawn on, in both themes.
    #[test]
    fn text_is_readable_in_both_themes() {
        for (name, p, dark) in [("light", &LIGHT, false), ("dark", &DARK, true)] {
            for (what, fg, bg) in [
                ("text on window", p.text, p.window),
                ("strong text on window", p.text_strong, p.window),
                ("text on button", p.text, p.button),
                ("strong text on hovered button", p.text_strong, p.button_hover),
                ("strong text on pressed button", p.text_strong, p.button_down),
                ("text on entry field", p.text, p.entry),
                ("changed-setting orange on window", changed_color(dark), p.window),
                ("danger red on window", danger_text(dark), p.window),
                ("white on selection", Color32::WHITE, p.selection),
                ("white on red toggle", Color32::WHITE, DANGER),
            ] {
                let c = contrast(fg, bg);
                assert!(c >= 4.5, "{name}: {what} has contrast {c:.2}, needs 4.5");
            }
        }
    }

    /// Choosing System / Light / Dark in the UI menu switches the whole look.
    #[test]
    fn the_ui_menu_switches_the_whole_look() {
        let mut harness = Harness::new(|ctx| {
            apply(ctx);
            egui::TopBottomPanel::top("menu").show(ctx, |ui| egui::menu::bar(ui, appearance_menu));
        });
        harness.ctx.set_theme(ThemePreference::Light);
        harness.run();
        assert_eq!(harness.ctx.style().visuals.panel_fill, LIGHT.window);

        harness.get_by_label("UI").click();
        harness.run();
        harness.get_by_label("Dark").click();
        harness.run();
        assert!(harness.ctx.style().visuals.dark_mode, "choosing Dark in the UI menu did not switch to the dark look");
        assert_eq!(harness.ctx.style().visuals.panel_fill, DARK.window);
        assert_eq!(harness.ctx.options(|o| o.theme_preference), ThemePreference::Dark);

        harness.get_by_label("UI").click();
        harness.run();
        harness.get_by_label("Light").click();
        harness.run();
        assert!(!harness.ctx.style().visuals.dark_mode);
        assert_eq!(harness.ctx.style().visuals.panel_fill, LIGHT.window);

        harness.get_by_label("UI").click();
        harness.run();
        harness.get_by_label("System").click();
        harness.run();
        assert_eq!(harness.ctx.options(|o| o.theme_preference), ThemePreference::System);
    }

    /// The embedded logo must decode, keep a transparent background and keep its wide proportions.
    #[test]
    fn the_embedded_logo_decodes_and_is_transparent() {
        let img = image::load_from_memory(LOGO_PNG).expect("logo decodes").to_rgba8();
        assert!(img.width() > img.height() * 2, "logo lost its proportions: {}x{}", img.width(), img.height());
        assert_eq!(img.get_pixel(0, 0)[3], 0, "the corner should be transparent, not a solid background");
        assert!(img.pixels().any(|p| p[3] == 255), "the logo has no solid pixels");
    }
}
