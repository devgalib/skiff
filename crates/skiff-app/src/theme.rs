// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Colors and global egui style.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Theme, ThemePreference};

pub const BG: Color32 = Color32::from_rgb(12, 15, 21);
pub const BG_DEEP: Color32 = Color32::from_rgb(9, 11, 16);
pub const SIDEBAR: Color32 = Color32::from_rgb(16, 20, 28);
pub const SURFACE: Color32 = Color32::from_rgb(21, 26, 35);
pub const SURFACE_HI: Color32 = Color32::from_rgb(29, 35, 47);
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(35, 43, 57);
pub const BORDER: Color32 = Color32::from_rgb(37, 45, 59);
pub const TEXT: Color32 = Color32::from_rgb(232, 236, 244);
pub const MUTED: Color32 = Color32::from_rgb(139, 149, 167);
pub const FAINT: Color32 = Color32::from_rgb(92, 101, 118);
pub const ACCENT: Color32 = Color32::from_rgb(108, 140, 255);
pub const ACCENT_HI: Color32 = Color32::from_rgb(132, 160, 255);
pub const ACCENT_2: Color32 = Color32::from_rgb(61, 214, 198);
pub const VIOLET: Color32 = Color32::from_rgb(162, 120, 255);
pub const SUCCESS: Color32 = Color32::from_rgb(61, 220, 151);
pub const WARNING: Color32 = Color32::from_rgb(255, 184, 76);
pub const DANGER: Color32 = Color32::from_rgb(255, 92, 122);

/// Gradient-friendly palette for device avatars.
pub const AVATARS: [Color32; 6] = [
    ACCENT,
    ACCENT_2,
    VIOLET,
    Color32::from_rgb(255, 140, 90),
    Color32::from_rgb(255, 96, 160),
    Color32::from_rgb(90, 190, 255),
];

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(ThemePreference::Dark);
    let mut style = (*ctx.style_of(Theme::Dark)).clone();

    style.text_styles = [
        (TextStyle::Heading, FontId::new(24.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
    ]
    .into();

    let sp = &mut style.spacing;
    sp.item_spacing = egui::vec2(8.0, 8.0);
    sp.button_padding = egui::vec2(12.0, 7.0);
    sp.interact_size.y = 30.0;
    sp.slider_width = 300.0;
    sp.scroll = egui::style::ScrollStyle::thin();

    style.animation_time = 0.14;

    let v = &mut style.visuals;
    v.dark_mode = true;
    v.panel_fill = BG;
    v.window_fill = SURFACE;
    v.extreme_bg_color = BG_DEEP;
    v.faint_bg_color = SURFACE;
    v.code_bg_color = BG_DEEP;
    v.window_corner_radius = CornerRadius::same(16);
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.menu_corner_radius = CornerRadius::same(10);
    v.hyperlink_color = ACCENT_HI;
    v.selection.bg_fill = ACCENT.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT_HI);
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.override_text_color = None;

    let r = CornerRadius::same(8);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = SURFACE;
    w.noninteractive.weak_bg_fill = SURFACE;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = SURFACE_HI;
    w.inactive.weak_bg_fill = SURFACE_HI;
    w.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.inactive.corner_radius = r;

    w.hovered.bg_fill = SURFACE_HOVER;
    w.hovered.weak_bg_fill = SURFACE_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.6));
    w.hovered.fg_stroke = Stroke::new(1.5_f32, TEXT);
    w.hovered.corner_radius = r;

    w.active.bg_fill = ACCENT.gamma_multiply(0.35);
    w.active.weak_bg_fill = ACCENT.gamma_multiply(0.35);
    w.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    w.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    w.active.corner_radius = r;

    w.open = w.active;

    ctx.set_style_of(Theme::Dark, style);
}
