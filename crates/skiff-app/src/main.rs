// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod background;
mod icon;
mod instance;
mod theme;
#[cfg(windows)]
mod toast_windows;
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
    install_crash_log();

    // SKIFF_CONFIG=path/to/settings.json runs with a separate profile
    // (portable installs, or two instances on one machine).
    let config = std::env::var_os("SKIFF_CONFIG").map(std::path::PathBuf::from);

    // Already running (perhaps hidden in the notification area)? Show that one.
    let settings_path = config.clone().unwrap_or_else(skiff_core::Settings::default_path);
    if instance::signal_existing(&settings_path) {
        return Ok(());
    }
    let instance = instance::Instance::claim(&settings_path);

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

    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    #[cfg(target_os = "linux")]
    choose_linux_backend(&mut options);
    eframe::run_native(
        "Skiff",
        options,
        Box::new(move |cc| Ok(Box::new(app::SkiffApp::new(cc, engine, icon, ICON_SIZE, instance)))),
    )
}

/// winit 0.30 delivers dropped files only on X11, not on native Wayland. On a
/// Wayland desktop (Fedora's default) Skiff therefore runs through XWayland so
/// drag and drop works. `SKIFF_WAYLAND=1` keeps native Wayland (sharper on
/// fractional scaling, but no drag and drop).
#[cfg(target_os = "linux")]
fn choose_linux_backend(options: &mut eframe::NativeOptions) {
    let has_x11 = std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty());
    let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty());
    let want_wayland = std::env::var("SKIFF_WAYLAND").is_ok_and(|v| v != "0" && !v.is_empty());
    if has_x11 && !(has_wayland && want_wayland) {
        options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            builder.with_x11();
        }));
    } else if has_wayland {
        app::DROP_SUPPORTED.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Writes panics to `crash.log` next to the settings file (and stderr), so a
/// crash leaves something to report.
fn install_crash_log() {
    let log = skiff_core::Settings::default_path().with_file_name("crash.log");
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let report = format!(
            "Skiff {} ({} {}) panicked in thread '{}': {info}\n{}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            thread.name().unwrap_or("unnamed"),
            std::backtrace::Backtrace::force_capture(),
        );
        if let Some(dir) = log.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&log, &report);
        default_hook(info);
    }));
}
