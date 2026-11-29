//! Half-circle gauge for the servo's travel. The green arc is the allowed range, the two round handles are the left and
//! right limits (drag them), the small triangle is the centre offset and the needle is the pulse the programmer is driving
//! right now (live telemetry). Angles are measured from straight up: left is negative, right is positive. A range value of
//! 250 is drawn at 90 degrees; the drawing scale is a visual aid only, the real unit of the range value is not known.

use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Pos2, Sense, Shape, Stroke};

const FULL_SCALE: f32 = 250.0;
const MIN_VALUE: f32 = 10.0;
const MAX_VALUE: f32 = 250.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Handle {
    Left,
    Right,
}

#[derive(Default)]
pub struct GaugeState {
    drag: Option<Handle>,
}

fn to_angle(value: f32) -> f32 {
    value / FULL_SCALE * 90.0
}

fn to_value(angle: f32) -> f32 {
    angle / 90.0 * FULL_SCALE
}

fn on_circle(c: Pos2, r: f32, angle_deg: f32) -> Pos2 {
    let a = angle_deg.to_radians();
    pos2(c.x + r * a.sin(), c.y - r * a.cos())
}

fn arc_points(c: Pos2, r: f32, a0: f32, a1: f32) -> Vec<Pos2> {
    let steps = (((a1 - a0).abs() / 2.0).ceil() as usize).max(2);
    (0..=steps).map(|i| on_circle(c, r, a0 + (a1 - a0) * i as f32 / steps as f32)).collect()
}

/// Draws the gauge. Returns true if the user changed `left` or `right` by dragging.
pub fn range_gauge(ui: &mut egui::Ui, state: &mut GaugeState, left: &mut f32, right: &mut f32, neutral: f32, live_pulse: f32, enabled: bool) -> bool {
    let width = ui.available_width().clamp(260.0, 400.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 175.0), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let c = pos2(rect.center().x, rect.bottom() - 22.0);
    let r = (width / 2.0 - 36.0).min(rect.height() - 58.0).max(40.0);
    let fg = ui.visuals().text_color();
    let alpha = if enabled { 255 } else { 110 };
    let green = Color32::from_rgba_unmultiplied(0x2E, 0xA0, 0x43, alpha);
    let orange = Color32::from_rgba_unmultiplied(0xF2, 0x8C, 0x28, (alpha as f32 * 0.55) as u8);
    let accent = Color32::from_rgba_unmultiplied(0x1F, 0x6F, 0xEB, alpha);
    let thick = 18.0;

    let (a_l, a_r) = (to_angle(*left), to_angle(*right));

    // track: muted orange outside the allowed range; green inside
    painter.add(Shape::line(arc_points(c, r, -90.0, 90.0), Stroke::new(thick, orange)));
    painter.add(Shape::line(arc_points(c, r, -a_l, a_r), Stroke::new(thick, green)));

    // ticks and labels every 10 degrees
    for d in (-90..=90).step_by(10) {
        let major = d % 30 == 0;
        let d = d as f32;
        painter.line_segment(
            [on_circle(c, r + thick / 2.0 + 3.0, d), on_circle(c, r + thick / 2.0 + if major { 11.0 } else { 7.0 }, d)],
            Stroke::new(if major { 1.6_f32 } else { 1.0_f32 }, fg),
        );
        if major {
            painter.text(on_circle(c, r + thick / 2.0 + 24.0, d), Align2::CENTER_CENTER, format!("{}", d.abs() as i32), FontId::proportional(11.0), fg);
        }
    }

    // centre marker (neutral offset): a small triangle, 0.2 degrees per unit (visual only)
    let n_angle = (neutral * 0.2).clamp(-25.0, 25.0);
    painter.add(Shape::convex_polygon(
        vec![on_circle(c, r - thick / 2.0 - 4.0, n_angle), on_circle(c, r - thick / 2.0 - 18.0, n_angle - 3.2), on_circle(c, r - thick / 2.0 - 18.0, n_angle + 3.2)],
        accent,
        Stroke::NONE,
    ));

    // live needle: output pulse, 1500 = straight up, +-1000 us = +-90 degrees
    let p_angle = ((live_pulse - 1500.0) / 1000.0 * 90.0).clamp(-90.0, 90.0);
    painter.line_segment([c, on_circle(c, r - thick / 2.0 - 22.0, p_angle)], Stroke::new(2.4_f32, fg));
    painter.circle_filled(c, 6.0, fg);

    // handles
    let handle_pos = |h: Handle, l: f32, rr: f32| match h {
        Handle::Left => on_circle(c, r, -to_angle(l)),
        Handle::Right => on_circle(c, r, to_angle(rr)),
    };
    let hover = if enabled { response.hover_pos().and_then(|p| hit(p, handle_pos(Handle::Left, *left, *right), handle_pos(Handle::Right, *left, *right))) } else { None };
    for h in [Handle::Left, Handle::Right] {
        let active = state.drag == Some(h) || hover == Some(h);
        let p = handle_pos(h, *left, *right);
        painter.circle(p, if active { 13.0 } else { 11.0 }, Color32::WHITE, Stroke::new(if active { 4.0_f32 } else { 3.0_f32 }, accent));
        if enabled {
            painter.circle_filled(p, 3.5, accent);
        }
    }

    // captions
    painter.text(pos2(c.x - r - 6.0, c.y + 14.0), Align2::CENTER_CENTER, format!("L {:.0}", *left), FontId::proportional(13.0), fg);
    painter.text(pos2(c.x + r + 6.0, c.y + 14.0), Align2::CENTER_CENTER, format!("R {:.0}", *right), FontId::proportional(13.0), fg);
    painter.text(pos2(c.x, c.y + 18.0), Align2::CENTER_CENTER, format!("Center {:+.0}", neutral), FontId::proportional(12.0), fg);
    painter.text(pos2(c.x, c.y - 46.0), Align2::CENTER_CENTER, format!("{:.0} us", live_pulse), FontId::proportional(12.0), fg);

    // mouse: drag the handles
    let mut changed = false;
    if enabled {
        if hover.is_some() || state.drag.is_some() {
            ui.output_mut(|o| o.cursor_icon = CursorIcon::PointingHand);
        }
        if response.drag_started() {
            if let Some(p) = response.interact_pointer_pos() {
                state.drag = hit(p, handle_pos(Handle::Left, *left, *right), handle_pos(Handle::Right, *left, *right));
            }
        }
        if response.dragged() {
            if let (Some(h), Some(p)) = (state.drag, response.interact_pointer_pos()) {
                // angle of the pointer around the centre, 0 = straight up
                let angle = (p.x - c.x).atan2(c.y - p.y).to_degrees();
                let v = to_value(if h == Handle::Left { -angle } else { angle }).round().clamp(MIN_VALUE, MAX_VALUE);
                match h {
                    Handle::Left => *left = v,
                    Handle::Right => *right = v,
                }
                changed = true;
            }
        }
    }
    if response.drag_stopped() {
        state.drag = None;
    }
    changed
}

fn hit(p: Pos2, left: Pos2, right: Pos2) -> Option<Handle> {
    const REACH: f32 = 18.0;
    let (dl, dr) = (p.distance(left), p.distance(right));
    if dl <= REACH && dl <= dr {
        Some(Handle::Left)
    } else if dr <= REACH {
        Some(Handle::Right)
    } else {
        None
    }
}

/// The stock window's ammeter: a dial from 0 A (-53 degrees) to 5 A (+53 degrees) with the needle at the current.
pub fn ammeter(ui: &mut egui::Ui, current_a: f32) {
    use axon_core::telemetry::{ammeter_angle_deg, MAX_CURRENT_A};
    let (rect, _) = ui.allocate_exact_size(vec2(210.0, 120.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let c = pos2(rect.center().x, rect.bottom() - 16.0);
    let r = 78.0;
    let fg = ui.visuals().text_color();
    let track = Color32::from_rgba_unmultiplied(0x80, 0x80, 0x80, 90);
    let green = Color32::from_rgb(0x2E, 0xA0, 0x43);
    let orange = Color32::from_rgb(0xF2, 0x8C, 0x28);

    let (a0, a4, a5) = (ammeter_angle_deg(0.0), ammeter_angle_deg(4.0), ammeter_angle_deg(MAX_CURRENT_A));
    painter.add(Shape::line(arc_points(c, r, a0, a5), Stroke::new(10.0_f32, track)));
    painter.add(Shape::line(arc_points(c, r, a0, a0.max(ammeter_angle_deg(current_a.min(4.0))).max(a0 + 0.5)), Stroke::new(10.0_f32, green)));
    if current_a > 4.0 {
        painter.add(Shape::line(arc_points(c, r, a4, ammeter_angle_deg(current_a)), Stroke::new(10.0_f32, orange)));
    }
    // ticks every 0.5 A, labels at whole amps
    for i in 0..=10 {
        let amps = i as f32 * 0.5;
        let a = ammeter_angle_deg(amps);
        let major = i % 2 == 0;
        painter.line_segment([on_circle(c, r + 8.0, a), on_circle(c, r + if major { 15.0 } else { 12.0 }, a)], Stroke::new(if major { 1.5_f32 } else { 1.0_f32 }, fg));
        if major {
            painter.text(on_circle(c, r + 26.0, a), Align2::CENTER_CENTER, format!("{}", i / 2), FontId::proportional(11.0), fg);
        }
    }
    painter.text(pos2(c.x, c.y - 30.0), Align2::CENTER_CENTER, "A", FontId::proportional(16.0), fg);
    painter.line_segment([c, on_circle(c, r - 12.0, ammeter_angle_deg(current_a))], Stroke::new(2.4_f32, fg));
    painter.circle_filled(c, 5.0, fg);
}
