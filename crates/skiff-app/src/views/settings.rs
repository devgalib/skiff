// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Settings: device, storage, performance (RAM + parallel streams), network.

use eframe::egui::{self, vec2, Align, Layout, RichText, ScrollArea, Slider, TextEdit, Ui};
use skiff_core::config::{CHUNK_SIZES_MB, MAX_MEMORY_MB, MAX_STREAMS, MIN_MEMORY_MB};
use skiff_core::protocol::DISCOVERY_PORT;
use skiff_core::{fmt, fsio, Engine, Settings};

use crate::app::{SkiffApp, ToastKind};
use crate::theme;
use crate::widgets::{self, ButtonKind};

const MB: u64 = 1024 * 1024;

pub struct SettingsUi {
    name: String,
    system_ram: u64,
}

impl SettingsUi {
    pub fn new(engine: &Engine) -> Self {
        let mut sys = sysinfo::System::new();
        sys.refresh_memory();
        Self { name: engine.settings().device_name, system_ram: sys.total_memory() }
    }

    fn max_memory_mb(&self) -> u64 {
        if self.system_ram == 0 {
            return 8 * 1024;
        }
        // Never offer more than ~75% of physical RAM.
        ((self.system_ram / MB) * 3 / 4).clamp(MIN_MEMORY_MB * 4, MAX_MEMORY_MB)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Preset {
    Light,
    Balanced,
    Fast,
    Custom,
}

impl Preset {
    fn values(self, max_mb: u64) -> Option<(u64, u32, u32)> {
        match self {
            Self::Light => Some((128, 2, 2)),
            Self::Balanced => Some((512, 4, 4)),
            Self::Fast => Some(((2048).min(max_mb), 8, 8)),
            Self::Custom => None,
        }
    }

    fn detect(s: &Settings, max_mb: u64) -> Self {
        [Self::Light, Self::Balanced, Self::Fast]
            .into_iter()
            .find(|p| p.values(max_mb) == Some((s.memory_budget_mb, s.parallel_streams, s.chunk_size_mb)))
            .unwrap_or(Self::Custom)
    }
}

pub fn show(app: &mut SkiffApp, ui: &mut Ui) {
    let mut s = app.engine.settings();
    let before = s.clone();
    let ctx = ui.ctx().clone();

    widgets::page_header(ui, "Settings", "Tune discovery, storage and how much of your hardware Skiff uses.", |_| {});

    ScrollArea::vertical().id_salt("settings").auto_shrink([false, false]).show(ui, |ui| {
        ui.set_max_width(820.0);

        // ---------------- Device ----------------
        widgets::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            widgets::section_title(ui, "This device", "How other devices see you on the network.");
            widgets::setting_row(ui, "Device name", "Shown to nearby devices.", |ui| {
                let resp = ui.add(TextEdit::singleline(&mut app.settings_ui.name).desired_width(240.0).margin(vec2(10.0, 7.0)));
                if resp.lost_focus() {
                    let name = app.settings_ui.name.trim().to_string();
                    if !name.is_empty() {
                        s.device_name = name;
                    } else {
                        app.settings_ui.name = s.device_name.clone();
                    }
                }
            });
            widgets::divider(ui);
            ui.label(RichText::new("Network addresses").size(14.5).color(theme::TEXT));
            ui.horizontal_wrapped(|ui| {
                let addrs = app.engine.local_addresses();
                if addrs.is_empty() {
                    ui.label(RichText::new("Not connected to a network").color(theme::WARNING));
                }
                for (iface, ip) in addrs {
                    egui::Frame::new().fill(theme::BG_DEEP).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
                        ui.label(RichText::new(format!("{ip}:{}", app.engine.port())).size(13.0).color(theme::TEXT).monospace());
                        ui.label(RichText::new(iface).size(11.5).color(theme::FAINT));
                    });
                }
            });
        });
        ui.add_space(14.0);

        // ---------------- Receiving ----------------
        widgets::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            widgets::section_title(ui, "Receiving", "Where incoming files go and who can skip the prompt.");
            ui.label(RichText::new("Save files to").size(14.5).color(theme::TEXT));
            ui.horizontal(|ui| {
                egui::Frame::new().fill(theme::BG_DEEP).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                    let w = (ui.available_width() - 230.0).max(160.0);
                    let g = widgets::truncated(ui, &s.download_dir.display().to_string(), 13.0, theme::TEXT, w);
                    ui.set_width(w);
                    ui.label(g);
                });
                if widgets::secondary(ui, "Change…").clicked() {
                    app.pick_download_dir(&ctx);
                }
                if widgets::ghost(ui, "Open").clicked() {
                    let _ = std::fs::create_dir_all(&s.download_dir);
                    fsio::open_in_file_manager(&s.download_dir);
                }
            });
            widgets::divider(ui);
            widgets::setting_row(
                ui,
                "Auto-accept trusted devices",
                "Transfers from trusted devices start without asking.",
                |ui| {
                    widgets::toggle(ui, &mut s.auto_accept_trusted);
                },
            );
            widgets::divider(ui);
            widgets::setting_row(
                ui,
                "Keep running when the window is closed",
                if cfg!(windows) {
                    "Skiff stays in the notification area (by the clock), visible to others and ready to receive. Closing while a transfer runs always asks first."
                } else {
                    "Skiff stays in the notification area, visible to others and ready to receive. Closing while a transfer runs always asks first."
                },
                |ui| {
                    widgets::toggle(ui, &mut s.run_in_background);
                },
            );
            ui.add_space(6.0);
            if s.trusted.is_empty() {
                ui.label(
                    RichText::new("No trusted devices yet. Turn on “Always accept” when you accept a transfer to add one.")
                        .size(12.5)
                        .color(theme::FAINT),
                );
            }
            let mut untrust = None;
            for t in &s.trusted {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("✔  {}", t.name)).size(13.5).color(theme::TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::button(ui, "Remove", ButtonKind::Ghost, true, None).clicked() {
                            untrust = Some(t.id.clone());
                        }
                    });
                });
            }
            if let Some(id) = untrust {
                s.trusted.retain(|t| t.id != id);
            }
        });
        ui.add_space(14.0);

        // ---------------- Performance ----------------
        let max_mb = app.settings_ui.max_memory_mb();
        widgets::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            widgets::section_title(ui, "Performance", "Trade memory for speed. Changes apply to new transfers right away.");

            let mut preset = Preset::detect(&s, max_mb);
            widgets::setting_row(ui, "Profile", "Quick presets, or tune each value below.", |ui| {
                let changed = widgets::segmented(
                    ui,
                    &mut preset,
                    &[(Preset::Light, "Light"), (Preset::Balanced, "Balanced"), (Preset::Fast, "Max speed"), (Preset::Custom, "Custom")],
                );
                if changed {
                    if let Some((m, st, c)) = preset.values(max_mb) {
                        s.memory_budget_mb = m;
                        s.parallel_streams = st;
                        s.chunk_size_mb = c;
                    }
                }
            });
            widgets::divider(ui);

            let ram = if app.settings_ui.system_ram > 0 {
                format!("This computer has {} of RAM.", fmt::bytes(app.settings_ui.system_ram))
            } else {
                String::new()
            };
            widgets::setting_row(
                ui,
                &format!("Memory for transfers: {}", fmt::bytes(s.memory_budget_mb * MB)),
                &format!("Upper limit for buffers across all transfers. {ram}"),
                |ui| {
                    ui.spacing_mut().slider_width = 230.0;
                    s.memory_budget_mb = s.memory_budget_mb.min(max_mb);
                    ui.add(Slider::new(&mut s.memory_budget_mb, MIN_MEMORY_MB..=max_mb).logarithmic(true).show_value(false));
                },
            );
            ui.add_space(4.0);
            widgets::setting_row(
                ui,
                &format!("Parallel connections: {}", s.parallel_streams),
                "More connections usually means faster Wi-Fi transfers. 4–8 is a good range.",
                |ui| {
                    ui.spacing_mut().slider_width = 230.0;
                    ui.add(Slider::new(&mut s.parallel_streams, 1..=MAX_STREAMS).show_value(false));
                },
            );
            ui.add_space(4.0);
            widgets::setting_row(ui, "Chunk size", "Bigger chunks suit huge files; smaller ones suit slow networks.", |ui| {
                let opts: Vec<(u32, String)> = CHUNK_SIZES_MB.iter().map(|c| (*c, format!("{c} MB"))).collect();
                let refs: Vec<(u32, &str)> = opts.iter().map(|(c, l)| (*c, l.as_str())).collect();
                widgets::segmented(ui, &mut s.chunk_size_mb, &refs);
            });
            widgets::divider(ui);
            let (used, total) = app.engine.memory_usage();
            ui.label(RichText::new(format!("Buffers in use right now: {} of {}", fmt::bytes(used), fmt::bytes(total))).size(12.5).color(theme::MUTED));
            let frac = if total > 0 { used as f32 / total as f32 } else { 0.0 };
            widgets::progress_bar(ui, frac, 6.0, theme::ACCENT, theme::WARNING, false);
        });
        ui.add_space(14.0);

        // ---------------- Network ----------------
        widgets::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            widgets::section_title(ui, "Network", "");
            widgets::setting_row(
                ui,
                "Transfer port (TCP)",
                &format!("Takes effect after restarting Skiff. Currently listening on {}.", app.engine.port()),
                |ui| {
                    ui.add(egui::DragValue::new(&mut s.port).range(1024..=65535));
                },
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "Firewall: allow TCP {} and UDP {DISCOVERY_PORT} on your private network. The Windows installer and the Fedora package set this up for you.",
                    s.port
                ))
                .size(12.5)
                .color(theme::MUTED),
            );
        });
        ui.add_space(14.0);

        // ---------------- About ----------------
        widgets::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.add(egui::Image::from_texture(egui::load::SizedTexture::from_handle(&app.logo)).fit_to_exact_size(vec2(40.0, 40.0)));
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("Skiff {}", skiff_core::VERSION)).size(15.0).strong().color(theme::TEXT));
                    ui.label(RichText::new("Native Rust app · no cloud, files go straight between your devices").size(12.5).color(theme::MUTED));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::ghost(ui, "Settings file").clicked() {
                        fsio::open_in_file_manager(app.engine.settings_path());
                    }
                });
            });
            widgets::divider(ui);
            // Appropriate Legal Notices (GPL-3.0 section 0) and author attribution (NOTICE).
            ui.label(RichText::new(skiff_core::COPYRIGHT).size(12.5).color(theme::TEXT));
            ui.label(
                RichText::new(
                    "Free software under the GNU General Public License v3.0 or later.                      It comes with absolutely no warranty. You may share and change it under the terms of that license.",
                )
                .size(12.0)
                .color(theme::MUTED),
            );
            ui.horizontal(|ui| {
                ui.hyperlink_to(RichText::new("Source code").size(12.5), skiff_core::REPOSITORY);
                ui.label(RichText::new("·").color(theme::MUTED));
                ui.hyperlink_to(RichText::new("License").size(12.5), format!("{}/blob/main/LICENSE", skiff_core::REPOSITORY));
                ui.label(RichText::new("·").color(theme::MUTED));
                ui.hyperlink_to(RichText::new("Report a problem").size(12.5), format!("{}/issues", skiff_core::REPOSITORY));
            });
        });
        ui.add_space(20.0);
    });

    if s != before {
        let port_changed = s.port != before.port;
        app.engine.update_settings(s);
        if port_changed {
            app.toast("Port saved. Restart Skiff to use it.", ToastKind::Info);
        }
    }
}
