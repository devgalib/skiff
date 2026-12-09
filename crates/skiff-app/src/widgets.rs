// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Custom-painted widgets that give the app its look.

use std::sync::Arc;

use eframe::egui::{
    self, epaint, pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Galley, Layout, Margin,
    Mesh, Painter, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui,
};
use skiff_core::Platform;

use crate::theme::{self, mix};

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Lays out single-line text, truncated with "…" to `width`.
pub fn truncated(ui: &Ui, text: &str, size: f32, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font(size), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    ui.painter().layout_job(job)
}

pub fn card() -> Frame {
    Frame::new()
        .fill(theme::SURFACE)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(16)
        .inner_margin(Margin::same(20))
}

pub fn page_header(ui: &mut Ui, title: &str, subtitle: &str, right: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).size(26.0).strong().color(theme::TEXT));
            ui.add_space(2.0);
            ui.label(RichText::new(subtitle).size(13.5).color(theme::MUTED));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), right);
    });
    ui.add_space(20.0);
}

pub fn section_title(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).size(17.0).strong().color(theme::TEXT));
    if !subtitle.is_empty() {
        ui.label(RichText::new(subtitle).size(12.5).color(theme::MUTED));
    }
    ui.add_space(10.0);
}

#[derive(Clone, Copy, PartialEq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

/// A rounded button. `width` = None sizes to the text.
pub fn button(ui: &mut Ui, label: &str, kind: ButtonKind, enabled: bool, width: Option<f32>) -> Response {
    // Full-width buttons (dialogs, composer) are taller than inline ones.
    let height = if kind == ButtonKind::Primary || width.is_some() { 40.0 } else { 34.0 };
    let text_color = match kind {
        ButtonKind::Primary => Color32::WHITE,
        ButtonKind::Danger => theme::DANGER,
        _ => theme::TEXT,
    };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font(14.0), text_color);
    let w = width.unwrap_or(galley.size().x + 30.0).max(galley.size().x + 20.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), sense);
    if ui.is_rect_visible(rect) {
        let hover = ui.ctx().animate_bool(resp.id.with("hover"), enabled && resp.hovered());
        let press = enabled && resp.is_pointer_button_down_on();
        let p = ui.painter();
        let radius = CornerRadius::same(10);
        match kind {
            ButtonKind::Primary => {
                let base = if enabled { theme::ACCENT } else { theme::SURFACE_HI };
                let fill = if press { mix(base, Color32::BLACK, 0.1) } else { mix(base, theme::ACCENT_HI, hover) };
                if enabled {
                    p.rect_filled(rect.expand(3.0 * hover), 13, theme::ACCENT.gamma_multiply(0.12 * hover));
                }
                p.rect_filled(rect, radius, fill);
            }
            ButtonKind::Secondary => {
                let fill = mix(theme::SURFACE_HI, theme::SURFACE_HOVER, hover);
                p.rect_filled(rect, radius, fill);
                p.rect_stroke(
                    rect,
                    radius,
                    Stroke::new(1.0_f32, mix(theme::BORDER, theme::ACCENT, hover * 0.6)),
                    StrokeKind::Inside,
                );
            }
            ButtonKind::Ghost | ButtonKind::Danger => {
                if hover > 0.0 {
                    let tint =
                        if kind == ButtonKind::Danger { theme::DANGER.gamma_multiply(0.12) } else { theme::SURFACE_HI };
                    p.rect_filled(rect, radius, tint.gamma_multiply(hover));
                }
            }
        }
        let color = if enabled { text_color } else { theme::FAINT };
        let galley = ui.painter().layout_no_wrap(label.to_owned(), font(14.0), color);
        p.galley(rect.center() - galley.size() / 2.0, galley, color);
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub fn primary(ui: &mut Ui, label: &str) -> Response {
    button(ui, label, ButtonKind::Primary, true, None)
}

pub fn secondary(ui: &mut Ui, label: &str) -> Response {
    button(ui, label, ButtonKind::Secondary, true, None)
}

pub fn ghost(ui: &mut Ui, label: &str) -> Response {
    button(ui, label, ButtonKind::Ghost, true, None)
}

/// Small square icon button.
pub fn icon_button(ui: &mut Ui, icon: &str, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let hover = ui.ctx().animate_bool(resp.id, resp.hovered());
    if hover > 0.0 {
        ui.painter().rect_filled(rect, 8, theme::SURFACE_HOVER.gamma_multiply(hover));
    }
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, font(13.0), mix(theme::MUTED, theme::TEXT, hover));
    resp.on_hover_text(tooltip).on_hover_cursor(CursorIcon::PointingHand)
}

/// Sidebar navigation entry.
pub fn nav_item(ui: &mut Ui, icon: &str, label: &str, selected: bool, badge: Option<usize>) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    let hover = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered());
    let sel = ui.ctx().animate_bool(resp.id.with("s"), selected);
    let p = ui.painter();
    let bg = sel.max(hover * 0.55);
    if bg > 0.0 {
        p.rect_filled(rect, 10, theme::SURFACE_HI.gamma_multiply(bg));
    }
    if sel > 0.0 {
        let bar = Rect::from_min_size(rect.left_top() + vec2(0.0, 11.0), vec2(3.0, 20.0));
        p.rect_filled(bar, 2, theme::ACCENT.gamma_multiply(sel));
    }
    let color = mix(theme::MUTED, theme::TEXT, sel.max(hover));
    let icon_color = mix(theme::MUTED, theme::ACCENT_HI, sel);
    p.text(pos2(rect.left() + 26.0, rect.center().y), Align2::CENTER_CENTER, icon, font(16.0), icon_color);
    p.text(pos2(rect.left() + 46.0, rect.center().y), Align2::LEFT_CENTER, label, font(14.5), color);
    if let Some(n) = badge.filter(|n| *n > 0) {
        let g = p.layout_no_wrap(n.to_string(), font(11.5), Color32::WHITE);
        let w = (g.size().x + 12.0).max(20.0);
        let b = Rect::from_center_size(pos2(rect.right() - 12.0 - w / 2.0, rect.center().y), vec2(w, 20.0));
        p.rect_filled(b, 10, theme::ACCENT);
        p.galley(b.center() - g.size() / 2.0, g, Color32::WHITE);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Colored status label.
pub fn pill(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let g = ui.painter().layout_no_wrap(text.to_owned(), font(12.0), color);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 24.0), Sense::hover());
    ui.painter().rect_filled(rect, 12, color.gamma_multiply(0.14));
    ui.painter().circle_filled(pos2(rect.left() + 10.0, rect.center().y), 3.0, color);
    ui.painter().galley(pos2(rect.left() + 16.0, rect.center().y - g.size().y / 2.0), g, color);
    resp
}

/// Round avatar: colored disc with the device's initial and a platform glyph.
pub fn avatar(painter: &Painter, center: Pos2, radius: f32, seed: &str, name: &str) {
    let hash = seed.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    let c = theme::AVATARS[(hash as usize) % theme::AVATARS.len()];
    painter.circle_filled(center, radius + 3.0, c.gamma_multiply(0.12));
    painter.circle_filled(center, radius, mix(c, theme::BG, 0.25));
    painter.circle_stroke(center, radius, Stroke::new(1.0_f32, mix(c, Color32::WHITE, 0.3)));
    let initial: String =
        name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    painter.text(center, Align2::CENTER_CENTER, initial, FontId::proportional(radius * 0.95), Color32::WHITE);
}

pub fn platform_icon(p: Platform) -> &'static str {
    match p {
        Platform::Windows => "🖥",
        Platform::Linux => "🐧",
        Platform::Macos => "💻",
        Platform::Android => "📱",
        Platform::Other => "🔗",
    }
}

/// Gradient progress bar with a moving sheen while active.
pub fn progress_bar(ui: &mut Ui, fraction: f32, height: f32, a: Color32, b: Color32, animate: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let p = ui.painter();
    let r = height / 2.0;
    p.rect_filled(rect, r, theme::BG_DEEP);
    let f = fraction.clamp(0.0, 1.0);
    if f <= 0.0 {
        return;
    }
    let fill = Rect::from_min_size(rect.min, vec2((rect.width() * f).max(height), height));
    gradient_pill(p, fill, a, b);
    if animate {
        let t = ui.input(|i| i.time) as f32;
        let w = 90.0;
        let x = fill.left() - w + ((t * 0.7).fract()) * (fill.width() + w * 2.0);
        let sheen = Rect::from_min_size(pos2(x, fill.top()), vec2(w, height)).intersect(fill);
        if sheen.width() > 0.0 {
            let mut mesh = Mesh::default();
            let mid = Color32::from_white_alpha(46);
            let clear = Color32::TRANSPARENT;
            let xm = sheen.center().x;
            for (x0, x1, c0, c1) in [(sheen.left(), xm, clear, mid), (xm, sheen.right(), mid, clear)] {
                let i = mesh.vertices.len() as u32;
                mesh.colored_vertex(pos2(x0, sheen.top() + 1.0), c0);
                mesh.colored_vertex(pos2(x1, sheen.top() + 1.0), c1);
                mesh.colored_vertex(pos2(x1, sheen.bottom() - 1.0), c1);
                mesh.colored_vertex(pos2(x0, sheen.bottom() - 1.0), c0);
                mesh.add_triangle(i, i + 1, i + 2);
                mesh.add_triangle(i, i + 2, i + 3);
            }
            p.add(Shape::mesh(mesh));
        }
        ui.ctx().request_repaint();
    }
}

/// A horizontal gradient capsule (fan-triangulated so the ends stay round).
fn gradient_pill(p: &Painter, rect: Rect, a: Color32, b: Color32) {
    let r = rect.height() / 2.0;
    let mut pts = Vec::with_capacity(40);
    let n = 12;
    for i in 0..=n {
        let ang = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / n as f32;
        pts.push(pos2(rect.left() + r + r * ang.cos(), rect.center().y - r * ang.sin()));
    }
    for i in 0..=n {
        let ang = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / n as f32;
        pts.push(pos2(rect.right() - r + r * ang.cos(), rect.center().y - r * ang.sin()));
    }
    let color_at = |x: f32| mix(a, b, (x - rect.left()) / rect.width().max(1.0));
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), color_at(rect.center().x));
    for q in &pts {
        mesh.colored_vertex(*q, color_at(q.x));
    }
    let count = pts.len() as u32;
    for i in 0..count {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % count);
    }
    p.add(Shape::mesh(mesh));
}

/// iOS-style switch.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool(resp.id, *on);
    let p = ui.painter();
    p.rect_filled(rect, 12, mix(theme::SURFACE_HOVER, theme::ACCENT, t));
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    p.circle_filled(pos2(x, rect.center().y), 9.0, Color32::WHITE);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Segmented control. Returns true when the value changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, current: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    Frame::new().fill(theme::BG_DEEP).corner_radius(10).inner_margin(Margin::same(3)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (value, label) in options {
                let sel = *current == *value;
                let g = ui.painter().layout_no_wrap(label.to_string(), font(13.0), theme::TEXT);
                let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 24.0, 30.0), Sense::click());
                let hover = ui.ctx().animate_bool(resp.id, resp.hovered());
                let p = ui.painter();
                if sel {
                    p.rect_filled(rect, 8, theme::SURFACE_HOVER);
                    p.rect_stroke(rect, 8, Stroke::new(1.0_f32, theme::ACCENT.gamma_multiply(0.5)), StrokeKind::Inside);
                } else if hover > 0.0 {
                    p.rect_filled(rect, 8, theme::SURFACE_HI.gamma_multiply(hover));
                }
                let color = if sel { theme::TEXT } else { mix(theme::MUTED, theme::TEXT, hover) };
                p.text(rect.center(), Align2::CENTER_CENTER, *label, font(13.0), color);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !sel {
                    *current = *value;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// A settings row: title + help text on the left, a control on the right.
pub fn setting_row(ui: &mut Ui, title: &str, help: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 260.0).max(200.0));
            ui.label(RichText::new(title).size(14.5).color(theme::TEXT));
            if !help.is_empty() {
                ui.label(RichText::new(help).size(12.5).color(theme::MUTED));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
}

pub fn divider(ui: &mut Ui) {
    ui.add_space(6.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, theme::BORDER);
    ui.add_space(6.0);
}

/// Points of a rounded rectangle outline (closed), for dashed borders.
pub fn rounded_rect_points(rect: Rect, r: f32) -> Vec<Pos2> {
    let mut pts = Vec::new();
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -90.0f32),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 90.0),
        (pos2(rect.left() + r, rect.top() + r), 180.0),
    ];
    for (c, start) in corners {
        for i in 0..=8 {
            let a = (start + 90.0 * i as f32 / 8.0).to_radians();
            pts.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
        }
    }
    pts.push(pts[0]);
    pts
}

pub fn dashed_rect(p: &Painter, rect: Rect, r: f32, stroke: Stroke) {
    p.extend(Shape::dashed_line(&rounded_rect_points(rect, r), stroke, 7.0, 5.0));
}

/// Small stat tile used on the transfers page.
pub fn stat_tile(ui: &mut Ui, width: f32, label: &str, value: &str, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 76.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 14, theme::SURFACE);
    p.rect_stroke(rect, 14, Stroke::new(1.0_f32, theme::BORDER), StrokeKind::Inside);
    p.rect_filled(Rect::from_min_size(rect.left_top() + vec2(16.0, 16.0), vec2(18.0, 3.0)), 2, accent);
    p.text(rect.left_top() + vec2(16.0, 26.0), Align2::LEFT_TOP, label, font(12.0), theme::MUTED);
    let g = truncated(ui, value, 19.0, theme::TEXT, width - 32.0);
    ui.painter().galley(rect.left_top() + vec2(16.0, 44.0), g, theme::TEXT);
}

#[allow(dead_code)]
pub fn shadow() -> epaint::Shadow {
    epaint::Shadow { offset: [0, 14], blur: 40, spread: 0, color: Color32::from_black_alpha(150) }
}
