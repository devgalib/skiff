// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Accept / decline dialog for incoming transfers.

use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, Id, Layout, Margin, Modal, RichText, Sense};
use skiff_core::fmt;

use crate::app::{Page, SkiffApp};
use crate::theme;
use crate::widgets::{self, ButtonKind};

#[derive(Default)]
pub struct IncomingUi {
    for_id: u64,
    trust: bool,
}

pub fn show(app: &mut SkiffApp, ctx: &egui::Context) {
    let requests = app.engine.incoming();
    let Some(req) = requests.first().cloned() else { return };
    if app.incoming_ui.for_id != req.id {
        app.incoming_ui = IncomingUi { for_id: req.id, trust: false };
    }
    let download_dir = app.engine.settings().download_dir;

    let modal = Modal::new(Id::new("incoming"))
        .frame(widgets::card().inner_margin(Margin::same(26)).corner_radius(20).shadow(widgets::shadow()))
        .backdrop_color(Color32::from_black_alpha(160));
    let resp = modal.show(ctx, |ui| {
        ui.set_width(460.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            widgets::avatar(ui.painter(), r.center(), 25.0, &req.from.id, &req.from.name);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.label(RichText::new("INCOMING TRANSFER").size(11.0).color(theme::ACCENT_HI));
                let g =
                    widgets::truncated(ui, &format!("{} wants to send you", req.from.name), 17.0, theme::TEXT, 360.0);
                ui.label(g);
                ui.label(
                    RichText::new(format!(
                        "{} {}  ·  {}",
                        widgets::platform_icon(req.from.platform),
                        req.from.platform.label(),
                        req.ip
                    ))
                    .size(12.5)
                    .color(theme::MUTED),
                );
            });
        });
        ui.add_space(16.0);

        // Summary block.
        egui::Frame::new().fill(theme::BG_DEEP).corner_radius(14).inner_margin(Margin::same(14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(fmt::bytes(req.total_bytes)).size(22.0).strong().color(theme::TEXT));
                ui.add_space(6.0);
                ui.label(RichText::new(fmt::count(req.file_count, "file", "files")).size(14.0).color(theme::MUTED));
            });
            ui.add_space(6.0);
            for root in req.roots.iter().take(5) {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                    let (glyph, color) = if root.dir { ("🗀", theme::ACCENT_2) } else { ("🗋", theme::ACCENT) };
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, glyph, widgets::font(14.0), color);
                    let w = ui.available_width() - 90.0;
                    let g = widgets::truncated(ui, &root.name, 13.5, theme::TEXT, w);
                    ui.label(g);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(fmt::bytes(root.size)).size(12.5).color(theme::MUTED));
                    });
                });
            }
            if req.root_count > 5 {
                ui.label(RichText::new(format!("+ {} more", req.root_count - 5)).size(12.5).color(theme::MUTED));
            }
        });
        ui.add_space(10.0);
        let w = ui.available_width();
        let g = widgets::truncated(ui, &format!("Saving to {}", download_dir.display()), 12.0, theme::FAINT, w);
        ui.label(g);
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            widgets::toggle(ui, &mut app.incoming_ui.trust);
            ui.label(RichText::new(format!("Always accept from {}", req.from.name)).size(13.5).color(theme::TEXT));
        });
        if requests.len() > 1 {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("{} more requests waiting", requests.len() - 1)).size(12.0).color(theme::WARNING),
            );
        }
        ui.add_space(18.0);

        let mut decision = None;
        ui.horizontal(|ui| {
            let half = (ui.available_width() - 8.0) / 2.0;
            if widgets::button(ui, "Decline", ButtonKind::Secondary, true, Some(half)).clicked() {
                decision = Some(false);
            }
            if widgets::button(ui, "Accept", ButtonKind::Primary, true, Some(half)).clicked() {
                decision = Some(true);
            }
        });
        // Countdown hint: requests expire on the sender after a few minutes.
        let left = 280u64.saturating_sub(req.received_at.elapsed().as_secs());
        ui.add_space(6.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        ui.painter().text(
            pos2(r.center().x, r.center().y),
            Align2::CENTER_CENTER,
            format!("Request expires in {}", fmt::duration(std::time::Duration::from_secs(left))),
            widgets::font(11.0),
            theme::FAINT,
        );
        decision
    });

    if let Some(accept) = resp.inner {
        app.engine.respond(req.id, accept, accept && app.incoming_ui.trust);
        if accept {
            app.page = Page::Transfers;
        }
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(500));
}
