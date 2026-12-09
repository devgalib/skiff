// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod icon;
mod theme;
mod views;
mod widgets;

use std::sync::Arc;

use eframe::egui;

const ICON_SIZE: u32 = 256;

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("SKIFF_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    // SKIFF_CONFIG=path/to/settings.json runs with a separate profile
    // (portable installs, or two instances on one machine).
    let config = std::env::var_os("SKIFF_CONFIG").map(std::path::PathBuf::from);
    let engine = match skiff_core::Engine::start(config) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Skiff could not start: {e:#}");
            std::process::exit(1);
        }
    };

    let icon = icon::render(ICON_SIZE);
    let viewport = egui::ViewportBuilder::default()
        .with_title("Skiff")
        .with_app_id("io.github.devgalib.Skiff")
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([920.0, 600.0])
        .with_icon(Arc::new(egui::IconData { rgba: icon.clone(), width: ICON_SIZE, height: ICON_SIZE }));

    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    eframe::run_native(
        "Skiff",
        options,
        Box::new(move |cc| Ok(Box::new(app::SkiffApp::new(cc, engine, icon, ICON_SIZE)))),
    )
}
