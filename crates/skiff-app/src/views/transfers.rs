// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Transfers page: live stats and a card per transfer.

use std::sync::Arc;

use eframe::egui::{self, pos2, vec2, Align, Align2, Layout, RichText, ScrollArea, Sense, Ui};
use skiff_core::{fmt, fsio, Direction, Transfer, TransferStatus};

use crate::app::SkiffApp;
use crate::theme::{self, mix};
use crate::widgets::{self, ButtonKind};

pub fn show(app: &mut SkiffApp, ui: &mut Ui) {
    let transfers = app.engine.transfers();
    let any_finished = transfers.iter().any(|t| !t.is_active());
    let mut clear = false;
    widgets::page_header(ui, "Transfers", "Everything you send and receive, live.", |ui| {
        if any_finished {
            clear = widgets::secondary(ui, "Clear finished").clicked();
        }
    });
    if clear {
        app.engine.clear_finished();
    }

    // Stats row.
    let (mut up, mut down, mut active) = (0.0, 0.0, 0);
    for t in &transfers {
        if t.is_active() {
            active += 1;
            match t.direction {
                Direction::Send => up += t.speed(),
                Direction::Receive => down += t.speed(),
            }
        }
    }
    let (mem_used, mem_total) = app.engine.memory_usage();
    let gap = 14.0;
    let tile_w = (ui.available_width() - gap * 3.0) / 4.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        widgets::stat_tile(ui, tile_w, "Upload", &fmt::speed(up), theme::ACCENT);
        widgets::stat_tile(ui, tile_w, "Download", &fmt::speed(down), theme::ACCENT_2);
        widgets::stat_tile(ui, tile_w, "Active transfers", &active.to_string(), theme::VIOLET);
        widgets::stat_tile(
            ui,
            tile_w,
            "Buffers in use",
            &format!("{} / {}", fmt::bytes(mem_used), fmt::bytes(mem_total)),
            theme::WARNING,
        );
    });
    ui.add_space(18.0);

    if transfers.is_empty() {
        empty(ui);
        return;
    }
    ScrollArea::vertical().id_salt("transfers").auto_shrink([false, false]).show(ui, |ui| {
        for t in &transfers {
            transfer_card(app, ui, t);
            ui.add_space(12.0);
        }
    });
}

fn empty(ui: &mut Ui) {
    let rect = ui.available_rect_before_wrap();
    let c = pos2(rect.center().x, rect.top() + 140.0);
    let p = ui.painter();
    p.circle_filled(c, 40.0, theme::SURFACE_HI);
    p.text(c, Align2::CENTER_CENTER, "⬍", widgets::font(30.0), theme::ACCENT_HI);
    p.text(c + vec2(0.0, 72.0), Align2::CENTER_CENTER, "No transfers yet", widgets::font(18.0), theme::TEXT);
    p.text(
        c + vec2(0.0, 98.0),
        Align2::CENTER_CENTER,
        "Send something from “Nearby devices” and it will show up here.",
        widgets::font(13.0),
        theme::MUTED,
    );
}

fn colors(t: &Transfer, st: &TransferStatus) -> (egui::Color32, egui::Color32) {
    match st {
        TransferStatus::Completed => (theme::SUCCESS, mix(theme::SUCCESS, theme::ACCENT_2, 0.5)),
        TransferStatus::Failed(_) | TransferStatus::Declined(_) => {
            (theme::DANGER, mix(theme::DANGER, theme::VIOLET, 0.4))
        }
        TransferStatus::Cancelled(_) => (theme::FAINT, theme::MUTED),
        TransferStatus::Paused => (theme::WARNING, mix(theme::WARNING, theme::DANGER, 0.3)),
        _ => match t.direction {
            Direction::Send => (theme::ACCENT, theme::VIOLET),
            Direction::Receive => (theme::ACCENT_2, theme::ACCENT),
        },
    }
}

fn transfer_card(app: &mut SkiffApp, ui: &mut Ui, t: &Arc<Transfer>) {
    let st = t.status();
    let (c1, c2) = colors(t, &st);
    widgets::card().inner_margin(egui::Margin::same(18)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            // Direction badge.
            let (badge, _) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::hover());
            let dir_color = if t.direction == Direction::Send { theme::ACCENT } else { theme::ACCENT_2 };
            ui.painter().rect_filled(badge, 12, dir_color.gamma_multiply(0.15));
            let glyph = if t.direction == Direction::Send { "⬆" } else { "⬇" };
            ui.painter().text(badge.center(), Align2::CENTER_CENTER, glyph, widgets::font(18.0), dir_color);
            ui.add_space(4.0);

            let right_w = 190.0;
            ui.vertical(|ui| {
                let w = (ui.available_width() - right_w).max(120.0);
                let title = widgets::truncated(ui, &t.title(), 15.5, theme::TEXT, w);
                ui.label(title);
                let dir = if t.direction == Direction::Send { "To" } else { "From" };
                let sub = format!(
                    "{dir} {}  ·  {} {}  ·  {}",
                    t.peer_name,
                    widgets::platform_icon(t.peer_platform),
                    t.peer_platform.label(),
                    t.peer_addr
                );
                let g = widgets::truncated(ui, &sub, 12.5, theme::MUTED, w);
                ui.label(g);
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let pill_color = match &st {
                    TransferStatus::Completed => theme::SUCCESS,
                    TransferStatus::Failed(_) | TransferStatus::Declined(_) => theme::DANGER,
                    TransferStatus::Paused | TransferStatus::WaitingForAccept => theme::WARNING,
                    TransferStatus::Cancelled(_) => theme::MUTED,
                    _ => c1,
                };
                widgets::pill(ui, st.label(), pill_color);
            });
        });
        ui.add_space(12.0);

        let moving = matches!(st, TransferStatus::Transferring | TransferStatus::Finalizing);
        let fraction = if matches!(
            st,
            TransferStatus::Preparing | TransferStatus::Connecting | TransferStatus::WaitingForAccept
        ) {
            0.0
        } else {
            t.progress()
        };
        widgets::progress_bar(ui, fraction, 8.0, c1, c2, moving);
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            let total = t.total_bytes();
            let mut line =
                format!("{} of {}  ·  {:.0}%", fmt::bytes(t.bytes_done()), fmt::bytes(total), fraction * 100.0);
            match &st {
                TransferStatus::Transferring | TransferStatus::Finalizing => {
                    line.push_str(&format!("  ·  {}", fmt::speed(t.speed())));
                    if let Some(eta) = t.eta() {
                        line.push_str(&format!("  ·  {} left", fmt::duration(eta)));
                    }
                }
                TransferStatus::Completed => {
                    line = format!(
                        "{}  ·  {}  ·  avg {}",
                        fmt::bytes(total),
                        fmt::duration(t.elapsed()),
                        fmt::speed(t.average_speed())
                    );
                }
                TransferStatus::WaitingForAccept => {
                    line = format!("{}  ·  waiting for {} to accept", fmt::bytes(total), t.peer_name)
                }
                TransferStatus::Preparing => line = "Scanning files…".into(),
                TransferStatus::Connecting => line = format!("Connecting to {}…", t.peer_addr),
                _ => {}
            }
            ui.label(RichText::new(line).size(13.0).color(theme::TEXT));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| actions(app, ui, t, &st));
        });

        let detail = match st.detail() {
            Some(d) => Some((d.to_string(), theme::DANGER)),
            None if t.is_active() && t.file_count() > 0 => {
                let mut s = format!("{} streams  ·  {} of {} files", t.streams(), t.files_done(), t.file_count());
                let cur = t.current_file();
                if !cur.is_empty() && matches!(st, TransferStatus::Transferring) {
                    s.push_str(&format!("  ·  {cur}"));
                }
                Some((s, theme::FAINT))
            }
            None if st == TransferStatus::Completed => Some((
                format!(
                    "{}{}",
                    fmt::count(t.file_count(), "file", "files"),
                    t.location().map(|p| format!("  ·  saved to {}", p.display())).unwrap_or_default()
                ),
                theme::FAINT,
            )),
            None => None,
        };
        if let Some((text, color)) = detail {
            let w = ui.available_width();
            let color = if color == theme::DANGER { mix(theme::DANGER, theme::TEXT, 0.15) } else { color };
            let g = widgets::truncated(ui, &text, 12.0, color, w);
            ui.label(g);
        }
    });
}

fn actions(app: &mut SkiffApp, ui: &mut Ui, t: &Arc<Transfer>, st: &TransferStatus) {
    let id = t.id;
    if st.is_finished() {
        if widgets::button(ui, "Remove", ButtonKind::Ghost, true, None).clicked() {
            app.engine.remove(id);
        }
        if t.direction == Direction::Receive && *st == TransferStatus::Completed {
            if let Some(loc) = t.location() {
                if widgets::secondary(ui, "🗁  Open folder").clicked() {
                    fsio::open_in_file_manager(&loc);
                }
            }
        }
        return;
    }
    if widgets::button(ui, "Cancel", ButtonKind::Danger, true, None).clicked() {
        app.engine.cancel(id);
    }
    let paused = match st {
        TransferStatus::Transferring => false,
        TransferStatus::Paused => true,
        _ => return,
    };
    let label = if paused { "▶  Resume" } else { "⏸  Pause" };
    if widgets::secondary(ui, label).clicked() {
        if paused {
            app.engine.resume(id);
        } else {
            app.engine.pause(id);
        }
    }
}
