// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! "Nearby devices": device grid on the left, send composer on the right.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CursorIcon, Layout, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, UiBuilder,
};
use skiff_core::{fmt, manifest, Peer};

use crate::app::{SkiffApp, ToastKind};
use crate::theme::{self, mix};
use crate::widgets::{self, ButtonKind};

/// One file or folder waiting in the send list.
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub bytes: Arc<AtomicU64>,
    pub files: Arc<AtomicU64>,
    pub counting: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Composer {
    pub items: Vec<Item>,
}

impl Composer {
    /// Adds paths, measuring folders on a background thread.
    pub fn add(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        for path in paths {
            if self.items.iter().any(|i| i.path == path) {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let item = Item {
                is_dir: meta.is_dir(),
                bytes: Arc::new(AtomicU64::new(if meta.is_dir() { 0 } else { meta.len() })),
                files: Arc::new(AtomicU64::new(if meta.is_dir() { 0 } else { 1 })),
                counting: Arc::new(AtomicBool::new(meta.is_dir())),
                path,
                name,
            };
            if item.is_dir {
                let (p, b, f, c, ctx) =
                    (item.path.clone(), item.bytes.clone(), item.files.clone(), item.counting.clone(), ctx.clone());
                std::thread::spawn(move || {
                    manifest::measure(&p, |bytes, files| {
                        b.store(bytes, Relaxed);
                        f.store(files, Relaxed);
                        ctx.request_repaint();
                    });
                    c.store(false, Relaxed);
                    ctx.request_repaint();
                });
            }
            self.items.push(item);
        }
    }

    fn totals(&self) -> (u64, u64, bool) {
        self.items.iter().fold((0, 0, false), |(b, f, c), i| {
            (b + i.bytes.load(Relaxed), f + i.files.load(Relaxed), c || i.counting.load(Relaxed))
        })
    }
}

pub fn show(app: &mut SkiffApp, ui: &mut Ui) {
    let peers = app.engine.peers();
    if let Some(sel) = &app.selected_peer {
        if !peers.iter().any(|p| &p.info.id == sel) {
            app.selected_peer = None;
        }
    }
    if app.selected_peer.is_none() && peers.len() == 1 {
        app.selected_peer = Some(peers[0].info.id.clone());
    }

    let mut scan = false;
    let mut manual = false;
    widgets::page_header(
        ui,
        "Nearby devices",
        "Devices on the same Wi-Fi running Skiff show up here automatically.",
        |ui| {
            manual = widgets::secondary(ui, "🖧  Connect by IP").clicked();
            scan = widgets::secondary(ui, "⟳  Scan").clicked();
        },
    );
    if scan {
        app.engine.scan();
        app.toast("Scanning the network…", ToastKind::Info);
    }
    if manual {
        app.open_manual_dialog();
    }

    let avail = ui.available_rect_before_wrap();
    let composer_w = 372.0;
    let gap = 24.0;
    let left = Rect::from_min_max(avail.min, pos2(avail.max.x - composer_w - gap, avail.max.y));
    let right = Rect::from_min_max(pos2(avail.max.x - composer_w, avail.min.y), avail.max);
    ui.scope_builder(UiBuilder::new().max_rect(left), |ui| peers_area(app, ui, &peers));
    ui.scope_builder(UiBuilder::new().max_rect(right), |ui| composer(app, ui, &peers));
}

fn peers_area(app: &mut SkiffApp, ui: &mut Ui, peers: &[Peer]) {
    if peers.is_empty() {
        radar(app, ui);
        return;
    }
    ScrollArea::vertical().id_salt("peers").auto_shrink([false, false]).show(ui, |ui| {
        let w = ui.available_width();
        let gap = 14.0;
        let cols = ((w + gap) / (250.0 + gap)).floor().max(1.0) as usize;
        let card_w = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        for row in peers.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for p in row {
                    let selected = app.selected_peer.as_deref() == Some(p.info.id.as_str());
                    let resp = device_card(ui, p, card_w, selected);
                    if resp.clicked() {
                        app.selected_peer = Some(p.info.id.clone());
                    }
                    if p.manual {
                        resp.context_menu(|ui| {
                            if ui.button("Remove this device").clicked() {
                                app.engine.forget_peer(&p.info.id);
                                ui.close_menu();
                            }
                        });
                    }
                }
            });
            ui.add_space(gap - 8.0);
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new("Tip: you can keep adding files and sending while other transfers are still running.")
                .size(12.0)
                .color(theme::FAINT),
        );
    });
}

fn device_card(ui: &mut Ui, peer: &Peer, width: f32, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 116.0), Sense::click());
    let hover = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered());
    let sel = ui.ctx().animate_bool(resp.id.with("s"), selected);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    if sel > 0.0 {
        p.rect_filled(rect.expand(4.0), 20, theme::ACCENT.gamma_multiply(0.10 * sel));
    }
    p.rect_filled(rect, 16, mix(theme::SURFACE, theme::SURFACE_HI, hover.max(sel * 0.6)));
    let border = mix(mix(theme::BORDER, theme::SURFACE_HOVER, hover), theme::ACCENT, sel);
    p.rect_stroke(rect, 16, Stroke::new(1.0 + sel * 0.5, border), StrokeKind::Inside);

    let av = pos2(rect.left() + 42.0, rect.top() + 42.0);
    widgets::avatar(p, av, 22.0, &peer.info.id, &peer.info.name);

    let text_x = rect.left() + 78.0;
    let text_w = rect.right() - text_x - 40.0;
    let name = widgets::truncated(ui, &peer.info.name, 16.0, theme::TEXT, text_w);
    ui.painter().galley(pos2(text_x, rect.top() + 22.0), name, theme::TEXT);
    let platform = if peer.manual { "Added by IP".to_string() } else { peer.info.platform.label().to_string() };
    let sub = widgets::truncated(
        ui,
        &format!("{} {}  ·  {}", widgets::platform_icon(peer.info.platform), platform, peer.ip),
        12.5,
        theme::MUTED,
        text_w + 30.0,
    );
    ui.painter().galley(pos2(text_x, rect.top() + 46.0), sub, theme::MUTED);

    let (dot, label) =
        if peer.manual { (theme::WARNING, "Waiting for reply") } else { (theme::SUCCESS, "Ready to receive") };
    let base = pos2(rect.left() + 20.0, rect.bottom() - 24.0);
    let p = ui.painter();
    p.circle_filled(base, 3.5, dot);
    p.text(base + vec2(10.0, 0.0), Align2::LEFT_CENTER, label, widgets::font(12.0), theme::MUTED);
    if sel > 0.0 {
        let c = pos2(rect.right() - 24.0, rect.top() + 24.0);
        p.circle_filled(c, 11.0, theme::ACCENT.gamma_multiply(sel));
        p.text(c, Align2::CENTER_CENTER, "✔", widgets::font(12.0), Color32::WHITE.gamma_multiply(sel));
    } else if hover > 0.0 {
        p.text(
            pos2(rect.right() - 20.0, rect.bottom() - 24.0),
            Align2::RIGHT_CENTER,
            "Select →",
            widgets::font(12.0),
            theme::ACCENT_HI.gamma_multiply(hover),
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Empty state: an animated radar while we look for devices.
fn radar(app: &SkiffApp, ui: &mut Ui) {
    let rect = ui.available_rect_before_wrap();
    let center = pos2(rect.center().x, rect.top() + (rect.height() * 0.36).clamp(150.0, 260.0));
    let t = ui.input(|i| i.time) as f32;
    let p = ui.painter();
    for k in 0..3 {
        let phase = (t * 0.45 + k as f32 / 3.0).fract();
        let r = 38.0 + phase * 120.0;
        let a = (1.0 - phase).powi(2) * 0.55;
        p.circle_stroke(center, r, Stroke::new(1.5_f32, theme::ACCENT.gamma_multiply(a)));
    }
    p.circle_filled(center, 38.0, theme::SURFACE_HI);
    p.circle_stroke(center, 38.0, Stroke::new(1.0_f32, theme::BORDER));
    let logo = Rect::from_center_size(center, vec2(40.0, 40.0));
    egui::Image::from_texture(egui::load::SizedTexture::from_handle(&app.logo)).paint_at(ui, logo);

    let mut y = center.y + 150.0;
    let p = ui.painter();
    p.text(pos2(center.x, y), Align2::CENTER_CENTER, "Looking for nearby devices…", widgets::font(19.0), theme::TEXT);
    y += 30.0;
    p.text(
        pos2(center.x, y),
        Align2::CENTER_CENTER,
        "Open Skiff on another computer connected to the same Wi-Fi.",
        widgets::font(13.5),
        theme::MUTED,
    );
    y += 22.0;
    let me = app.engine.device();
    let ip = app.engine.local_addresses().first().map(|(_, ip)| ip.to_string()).unwrap_or_else(|| "no network".into());
    p.text(
        pos2(center.x, y),
        Align2::CENTER_CENTER,
        format!("This device: {}  ·  {ip}:{}", me.name, app.engine.port()),
        widgets::font(12.5),
        theme::FAINT,
    );
    y += 30.0;
    p.text(
        pos2(center.x, y),
        Align2::CENTER_CENTER,
        "Not showing up? Use “Connect by IP”, and allow Skiff through the firewall.",
        widgets::font(12.0),
        theme::FAINT,
    );
    ui.ctx().request_repaint_after(Duration::from_millis(33));
}

fn composer(app: &mut SkiffApp, ui: &mut Ui, peers: &[Peer]) {
    let target = peers.iter().find(|p| app.selected_peer.as_deref() == Some(p.info.id.as_str())).cloned();
    let ctx = ui.ctx().clone();
    let full_h = ui.available_height();
    widgets::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(full_h - 42.0);

        ui.label(RichText::new("Send").size(19.0).strong().color(theme::TEXT));
        match &target {
            Some(p) => ui.label(RichText::new(format!("to {}", p.info.name)).size(13.0).color(theme::ACCENT_HI)),
            None => ui.label(RichText::new("Pick a device on the left").size(13.0).color(theme::MUTED)),
        };
        ui.add_space(12.0);

        // Drop zone.
        let empty = app.compose.items.is_empty();
        let can_drop = crate::app::DROP_SUPPORTED.load(std::sync::atomic::Ordering::Relaxed);
        let zone_h = if empty { 176.0 } else { 92.0 };
        let (zone, zresp) = ui.allocate_exact_size(vec2(ui.available_width(), zone_h), Sense::click());
        let files_hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let hot = ctx.animate_bool(zresp.id, zresp.hovered() || files_hovering);
        let p = ui.painter();
        p.rect_filled(zone, 14, mix(theme::BG_DEEP, theme::ACCENT.gamma_multiply(0.10), hot));
        widgets::dashed_rect(p, zone.shrink(1.0), 14.0, Stroke::new(1.3_f32, mix(theme::BORDER, theme::ACCENT, hot)));
        if empty {
            p.circle_filled(zone.center() - vec2(0.0, 34.0), 24.0, theme::ACCENT.gamma_multiply(0.14));
            p.text(zone.center() - vec2(0.0, 34.0), Align2::CENTER_CENTER, "⬆", widgets::font(22.0), theme::ACCENT_HI);
            p.text(
                zone.center() + vec2(0.0, 10.0),
                Align2::CENTER_CENTER,
                if can_drop { "Drop files or folders here" } else { "Click to choose files" },
                widgets::font(15.0),
                theme::TEXT,
            );
            p.text(
                zone.center() + vec2(0.0, 32.0),
                Align2::CENTER_CENTER,
                if can_drop {
                    "or click to browse — any size, any number"
                } else {
                    "or use Add files / Add folder — any size"
                },
                widgets::font(12.0),
                theme::MUTED,
            );
        } else {
            p.text(
                zone.center() - vec2(0.0, 9.0),
                Align2::CENTER_CENTER,
                if can_drop { "➕  Drop more here" } else { "➕  Add more" },
                widgets::font(14.0),
                theme::TEXT,
            );
            p.text(
                zone.center() + vec2(0.0, 13.0),
                Align2::CENTER_CENTER,
                "or click to add files",
                widgets::font(12.0),
                theme::MUTED,
            );
        }
        if zresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            app.pick_to_send(&ctx, false);
        }
        ui.add_space(10.0);

        ui.columns(2, |cols| {
            let w = cols[0].available_width();
            if widgets::button(&mut cols[0], "🗋  Add files", ButtonKind::Secondary, true, Some(w)).clicked() {
                app.pick_to_send(&ctx, false);
            }
            let w = cols[1].available_width();
            if widgets::button(&mut cols[1], "🗀  Add folder", ButtonKind::Secondary, true, Some(w)).clicked() {
                app.pick_to_send(&ctx, true);
            }
        });
        ui.add_space(8.0);

        // Item list.
        let footer_h = 104.0;
        let list_h = (ui.available_height() - footer_h).max(60.0);
        let mut remove = None;
        ScrollArea::vertical().id_salt("compose").max_height(list_h).auto_shrink([false, true]).show(ui, |ui| {
            for (i, item) in app.compose.items.iter().enumerate() {
                if item_row(ui, item) {
                    remove = Some(i);
                }
            }
        });
        if let Some(i) = remove {
            app.compose.items.remove(i);
        }

        // Footer pinned to the bottom of the card.
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let (bytes, files, counting) = app.compose.totals();
            let ready = target.is_some() && !app.compose.items.is_empty();
            let label = match &target {
                Some(p) if ready => format!("Send to {}", p.info.name),
                Some(_) => "Add something to send".to_string(),
                None => "Select a device first".to_string(),
            };
            let w = ui.available_width();
            if widgets::button(ui, &label, ButtonKind::Primary, ready, Some(w)).clicked() {
                if let Some(peer) = &target {
                    let paths: Vec<PathBuf> = app.compose.items.drain(..).map(|i| i.path).collect();
                    app.engine.send(peer, paths);
                    app.toast(format!("Sending to {}…", peer.info.name), ToastKind::Info);
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let summary = if app.compose.items.is_empty() {
                    "Nothing selected".to_string()
                } else {
                    format!(
                        "{} · {}{}",
                        fmt::count(files, "file", "files"),
                        fmt::bytes(bytes),
                        if counting { " (counting…)" } else { "" }
                    )
                };
                ui.label(RichText::new(summary).size(13.0).color(theme::MUTED));
                if !app.compose.items.is_empty() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::button(ui, "Clear", ButtonKind::Ghost, true, None).clicked() {
                            app.compose.items.clear();
                        }
                    });
                }
            });
        });
    });
}

/// Returns true if the remove button was clicked.
fn item_row(ui: &mut Ui, item: &Item) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    let hover = ui.ctx().animate_bool(resp.id, resp.hovered());
    let p = ui.painter();
    if hover > 0.0 {
        p.rect_filled(rect, 10, theme::SURFACE_HI.gamma_multiply(hover));
    }
    let icon_rect = Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(30.0, 30.0));
    let color = if item.is_dir { theme::ACCENT_2 } else { theme::ACCENT };
    p.rect_filled(icon_rect, 8, color.gamma_multiply(0.14));
    p.text(icon_rect.center(), Align2::CENTER_CENTER, if item.is_dir { "🗀" } else { "🗋" }, widgets::font(15.0), color);

    let bytes = item.bytes.load(Relaxed);
    let detail = if item.is_dir {
        let files = item.files.load(Relaxed);
        let base = format!("Folder · {} · {}", fmt::count(files, "file", "files"), fmt::bytes(bytes));
        if item.counting.load(Relaxed) {
            format!("{base} …")
        } else {
            base
        }
    } else {
        fmt::bytes(bytes)
    };
    let text_w = rect.width() - 90.0;
    let name = widgets::truncated(ui, &item.name, 14.0, theme::TEXT, text_w);
    ui.painter().galley(pos2(rect.left() + 46.0, rect.top() + 6.0), name, theme::TEXT);
    let d = widgets::truncated(ui, &detail, 12.0, theme::MUTED, text_w);
    ui.painter().galley(pos2(rect.left() + 46.0, rect.top() + 25.0), d, theme::MUTED);

    let btn = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(28.0, 28.0));
    let mut removed = false;
    ui.scope_builder(UiBuilder::new().max_rect(btn), |ui| {
        removed = widgets::icon_button(ui, "✖", "Remove").clicked();
    });
    removed
}
