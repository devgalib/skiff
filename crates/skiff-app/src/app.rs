// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Application shell: sidebar, page routing, dialogs, toasts and drag & drop.

use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, Frame, Id, Layout, Margin, Modal, Order, RichText, Sense, Stroke,
    TextEdit, Ui,
};
use skiff_core::protocol::DEFAULT_TRANSFER_PORT;
use skiff_core::{Direction, Engine, TransferStatus};

use crate::background::{Request, Shell};
use crate::instance::Instance;
use crate::theme;
use crate::views;
use crate::widgets::{self, ButtonKind};

/// False when the window system can't deliver dropped files (native Wayland
/// with winit 0.30); the send area then only offers its buttons.
pub static DROP_SUPPORTED: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Devices,
    Transfers,
    Settings,
}

pub enum Picked {
    Send(Vec<PathBuf>),
    DownloadDir(PathBuf),
    DialogFailed,
}

#[derive(Clone, Copy)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

pub struct Toast {
    text: String,
    kind: ToastKind,
    born: Instant,
}

pub struct SkiffApp {
    pub engine: Engine,
    pub page: Page,
    pub logo: egui::TextureHandle,
    pub compose: views::devices::Composer,
    pub selected_peer: Option<String>,
    pub settings_ui: views::settings::SettingsUi,
    pub incoming_ui: views::incoming::IncomingUi,
    toasts: Vec<Toast>,
    picks_tx: Sender<Picked>,
    picks_rx: Receiver<Picked>,
    seen_finished: HashSet<u64>,
    seen_requests: HashSet<u64>,
    manual_open: bool,
    manual_addr: String,
    manual_error: Option<String>,
    pub shell: Arc<Shell>,
    /// Kept for the app's lifetime; dropping it on quit removes the lock file.
    _instance: Option<Instance>,
    /// The "transfers are still running" question is open.
    close_prompt: bool,
    close_remember: bool,
    /// The window may really close now.
    quitting: bool,
    #[cfg(feature = "screenshot")]
    shot: Option<(PathBuf, Instant, bool)>,
}

impl SkiffApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        engine: Engine,
        icon: Vec<u8>,
        icon_size: u32,
        instance: Option<Instance>,
    ) -> Self {
        theme::apply(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        engine.on_change(move || ctx.request_repaint());
        let size = icon_size as usize;
        let logo = cc.egui_ctx.load_texture(
            "logo",
            egui::ColorImage::from_rgba_unmultiplied([size, size], &icon),
            egui::TextureOptions::LINEAR,
        );
        let (picks_tx, picks_rx) = channel();
        let settings_ui = views::settings::SettingsUi::new(&engine);
        let shell = Shell::new(cc.egui_ctx.clone());
        #[cfg(windows)]
        shell.set_native_window(cc);
        shell.start(engine.watch());
        if let Some(i) = &instance {
            let s = shell.clone();
            i.serve(move || s.show_window());
        }
        #[allow(unused_mut)]
        let mut app = Self {
            engine,
            page: Page::Devices,
            logo,
            compose: Default::default(),
            selected_peer: None,
            settings_ui,
            incoming_ui: Default::default(),
            toasts: Vec::new(),
            picks_tx,
            picks_rx,
            seen_finished: HashSet::new(),
            seen_requests: HashSet::new(),
            manual_open: false,
            manual_addr: String::new(),
            manual_error: None,
            shell,
            _instance: instance,
            close_prompt: false,
            close_remember: false,
            quitting: false,
            #[cfg(feature = "screenshot")]
            shot: None,
        };
        #[cfg(feature = "screenshot")]
        app.init_screenshot(&cc.egui_ctx);
        app
    }

    pub fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.toasts.push(Toast { text: text.into(), kind, born: Instant::now() });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    /// Opens a native picker off the UI thread so the UI keeps rendering.
    pub fn pick_to_send(&self, ctx: &egui::Context, folders: bool) {
        self.run_dialog(ctx, move || {
            let dialog = rfd::FileDialog::new();
            let picked = if folders {
                dialog.set_title("Choose folders to send").pick_folders()
            } else {
                dialog.set_title("Choose files to send").pick_files()
            };
            picked.filter(|p| !p.is_empty()).map(Picked::Send)
        });
    }

    pub fn pick_download_dir(&self, ctx: &egui::Context) {
        let start = self.engine.settings().download_dir;
        self.run_dialog(ctx, move || {
            rfd::FileDialog::new()
                .set_title("Where should received files go?")
                .set_directory(start)
                .pick_folder()
                .map(Picked::DownloadDir)
        });
    }

    /// Runs a file dialog inside the engine's runtime (the Linux desktop portal
    /// backend needs one). If the dialog fails, the app shows a message instead
    /// of going down with it.
    fn run_dialog(&self, ctx: &egui::Context, dialog: impl FnOnce() -> Option<Picked> + Send + 'static) {
        let tx = self.picks_tx.clone();
        let ctx = ctx.clone();
        self.engine.spawn_blocking(move || {
            let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(dialog)) {
                Ok(Some(picked)) => picked,
                Ok(None) => return,
                Err(_) => Picked::DialogFailed,
            };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    pub fn open_manual_dialog(&mut self) {
        self.manual_open = true;
        self.manual_error = None;
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(p) = self.picks_rx.try_recv() {
            match p {
                Picked::Send(paths) => {
                    self.compose.add(paths, ctx);
                    self.page = Page::Devices;
                }
                Picked::DownloadDir(dir) => {
                    let mut s = self.engine.settings();
                    s.download_dir = dir;
                    self.engine.update_settings(s);
                    self.toast("Download folder updated", ToastKind::Success);
                }
                Picked::DialogFailed => {
                    self.toast("The file chooser could not be opened", ToastKind::Error);
                }
            }
        }

        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            let n = dropped.len();
            self.compose.add(dropped, ctx);
            self.page = Page::Devices;
            self.toast(
                format!("Added {} to the send list", skiff_core::fmt::count(n as u64, "item", "items")),
                ToastKind::Info,
            );
        }

        for t in self.engine.transfers() {
            let st = t.status();
            if !st.is_finished() || !self.seen_finished.insert(t.id) {
                continue;
            }
            let title = t.title();
            let (text, kind) = match (&st, t.direction) {
                (TransferStatus::Completed, Direction::Send) => {
                    (format!("Sent “{title}” to {}", t.peer_name), ToastKind::Success)
                }
                (TransferStatus::Completed, Direction::Receive) => {
                    (format!("Received “{title}” from {}", t.peer_name), ToastKind::Success)
                }
                (TransferStatus::Declined(_), _) => (format!("{} declined “{title}”", t.peer_name), ToastKind::Error),
                (TransferStatus::Failed(e), _) => (format!("“{title}” failed: {e}"), ToastKind::Error),
                (TransferStatus::Cancelled(r), _) => (format!("“{title}”: {r}"), ToastKind::Info),
                _ => continue,
            };
            self.toast(text, kind);
        }

        // Ask the OS to flash the taskbar/dock for new incoming requests.
        for req in self.engine.incoming() {
            if self.seen_requests.insert(req.id) {
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                    egui::UserAttentionType::Informational,
                ));
            }
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add(
                egui::Image::from_texture(egui::load::SizedTexture::from_handle(&self.logo))
                    .fit_to_exact_size(vec2(38.0, 38.0)),
            );
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.add_space(1.0);
                ui.label(RichText::new("Skiff").size(18.0).strong().color(theme::TEXT));
                ui.label(RichText::new("Wi-Fi file transfer").size(11.5).color(theme::MUTED));
            });
        });
        ui.add_space(30.0);
        ui.label(RichText::new("MENU").size(11.0).color(theme::FAINT));
        ui.add_space(4.0);

        let active = self.engine.transfers().iter().filter(|t| t.is_active()).count();
        let peers = self.engine.peers().len();
        let items = [
            (Page::Devices, "📡", "Nearby devices", Some(peers)),
            (Page::Transfers, "⬍", "Transfers", Some(active)),
            (Page::Settings, "⚙", "Settings", None),
        ];
        for (page, icon, label, badge) in items {
            if widgets::nav_item(ui, icon, label, self.page == page, badge).clicked() {
                self.page = page;
            }
        }

        // "This device" card pinned to the bottom of the sidebar.
        let dev = self.engine.device();
        let ip =
            self.engine.local_addresses().first().map(|(_, ip)| ip.to_string()).unwrap_or_else(|| "offline".into());
        let err = self.engine.discovery_error();
        let card_h = if err.is_some() { 150.0 } else { 104.0 };
        let area = ui.available_rect_before_wrap();
        let card = egui::Rect::from_min_max(pos2(area.left(), area.bottom() - card_h), area.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(card).layout(Layout::top_down(Align::Min)), |ui| {
            Frame::new()
                .fill(theme::SURFACE)
                .corner_radius(12)
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0_f32, theme::BORDER))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    {
                        ui.horizontal(|ui| {
                            let (dot, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                            let color = if err.is_some() { theme::WARNING } else { theme::SUCCESS };
                            ui.painter().circle_filled(dot.center(), 6.5, color.gamma_multiply(0.18));
                            ui.painter().circle_filled(dot.center(), 4.0, color);
                            ui.label(
                                RichText::new(if err.is_some() { "Limited visibility" } else { "Visible on network" })
                                    .size(12.0)
                                    .color(theme::MUTED),
                            );
                        });
                        let w = ui.available_width();
                        let g = widgets::truncated(ui, &dev.name, 14.5, theme::TEXT, w);
                        ui.label(g);
                        ui.label(
                            RichText::new(format!("{ip} · port {}", self.engine.port())).size(12.0).color(theme::FAINT),
                        );
                        if let Some(e) = err {
                            ui.label(RichText::new(e).size(11.0).color(theme::WARNING));
                        }
                    }
                });
        });
    }

    fn manual_dialog(&mut self, ctx: &egui::Context) {
        if !self.manual_open {
            return;
        }
        let modal = Modal::new(Id::new("manual-ip"))
            .frame(widgets::card().inner_margin(Margin::same(24)).shadow(widgets::shadow()))
            .backdrop_color(Color32::from_black_alpha(150));
        let resp = modal.show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new("Connect by IP address").size(19.0).strong().color(theme::TEXT));
            ui.label(
                RichText::new("Use this when the other device doesn't appear automatically (for example on guest or office Wi-Fi). The address is shown at the bottom-left of Skiff on that device.")
                    .size(12.5)
                    .color(theme::MUTED),
            );
            ui.add_space(12.0);
            let edit = ui.add(
                TextEdit::singleline(&mut self.manual_addr)
                    .hint_text(format!("192.168.1.20  or  192.168.1.20:{DEFAULT_TRANSFER_PORT}"))
                    .desired_width(f32::INFINITY)
                    .margin(vec2(10.0, 8.0)),
            );
            edit.request_focus();
            if let Some(e) = &self.manual_error {
                ui.label(RichText::new(e).size(12.5).color(theme::DANGER));
            }
            ui.add_space(14.0);
            let mut submit = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let mut close = false;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                submit |= widgets::primary(ui, "Add device").clicked();
                close = widgets::button(ui, "Cancel", ButtonKind::Ghost, true, None).clicked();
            });
            (submit, close)
        });
        let (submit, close) = resp.inner;
        if close || (resp.should_close() && !submit) {
            self.manual_open = false;
            return;
        }
        if submit {
            let text = self.manual_addr.trim();
            let addr = text
                .parse::<SocketAddr>()
                .ok()
                .or_else(|| text.parse::<IpAddr>().ok().map(|ip| SocketAddr::new(ip, DEFAULT_TRANSFER_PORT)));
            match addr {
                Some(addr) => {
                    let id = self.engine.add_manual_peer(addr);
                    self.selected_peer = Some(id);
                    self.manual_open = false;
                    self.manual_addr.clear();
                    self.page = Page::Devices;
                    self.toast(format!("Added {addr}"), ToastKind::Success);
                }
                None => self.manual_error = Some("That doesn't look like an IP address.".into()),
            }
        }
    }

    /// Transfers and offers waiting for an answer: what closing would stop.
    fn busy_count(&self) -> usize {
        self.engine.transfers().iter().filter(|t| t.is_active()).count() + self.engine.incoming().len()
    }

    /// The window's close button (or Alt+F4, or the taskbar's "Close window").
    fn on_close_requested(&mut self, ctx: &egui::Context) {
        if self.busy_count() > 0 {
            self.close_prompt = true;
        } else if self.engine.settings().run_in_background {
            self.shell.hide_window(0);
        } else {
            self.quit(ctx);
        }
    }

    /// "Quit Skiff" in the tray menu: asks first while something is running.
    fn on_quit_requested(&mut self, ctx: &egui::Context) {
        if self.busy_count() > 0 {
            self.close_prompt = true;
        } else {
            self.quit(ctx);
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        self.shell.remove_tray();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn keep_running(&mut self) {
        if self.close_remember {
            let mut s = self.engine.settings();
            s.run_in_background = true;
            self.engine.update_settings(s);
            self.settings_ui = views::settings::SettingsUi::new(&self.engine);
        }
        self.close_prompt = false;
        self.shell.hide_window(self.engine.transfers().iter().filter(|t| t.is_active()).count());
    }

    /// Asked when closing would stop transfers: keep them running in the
    /// background (the default), or quit and stop them.
    fn close_dialog(&mut self, ctx: &egui::Context) {
        if !self.close_prompt {
            return;
        }
        let active: Vec<_> = self.engine.transfers().into_iter().filter(|t| t.is_active()).collect();
        let waiting = self.engine.incoming().len();
        if active.is_empty() && waiting == 0 {
            // Everything finished while the question was open: nothing to lose.
            self.close_prompt = false;
            return;
        }
        let total: u64 = active.iter().map(|t| t.total_bytes()).sum();
        let done: u64 = active.iter().map(|t| t.bytes_done()).sum::<u64>().min(total);
        let what = match active.len() {
            0 => format!(
                "{} waiting for your answer",
                skiff_core::fmt::count(waiting as u64, "device is", "devices are")
            ),
            1 => format!("“{}” is {:.0}% done", active[0].title(), active[0].progress() * 100.0),
            n => format!(
                "{n} transfers are {:.0}% done ({} of {})",
                if total > 0 { done as f64 * 100.0 / total as f64 } else { 0.0 },
                skiff_core::fmt::bytes(done),
                skiff_core::fmt::bytes(total)
            ),
        };
        let then = if self.shell.has_tray() {
            "Keep Skiff running to finish them in the background; their progress shows on Skiff's icon in the notification area."
        } else {
            "Keep Skiff running to finish them with the window minimized."
        };
        let modal = Modal::new(Id::new("close-while-busy"))
            .frame(widgets::card().inner_margin(Margin::same(26)).shadow(widgets::shadow()))
            .backdrop_color(Color32::from_black_alpha(160));
        let mut choice: Option<bool> = None;
        let mut cancel = false;
        let resp = modal.show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new("Transfers are still running").size(20.0).strong().color(theme::TEXT));
            ui.add_space(6.0);
            ui.label(RichText::new(format!("{what}. Quitting now stops them. {then}")).size(13.5).color(theme::MUTED));
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                widgets::toggle(ui, &mut self.close_remember);
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Always keep running in the background when I close the window")
                        .size(13.0)
                        .color(theme::TEXT),
                );
            });
            ui.add_space(20.0);
            ui.horizontal(|ui| {
                cancel = widgets::button(ui, "Cancel", ButtonKind::Ghost, true, None).clicked();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::primary(ui, "Keep running").clicked() {
                        choice = Some(true);
                    }
                    if widgets::button(ui, "Quit and stop", ButtonKind::Danger, true, None).clicked() {
                        choice = Some(false);
                    }
                });
            });
        });
        match choice {
            Some(true) => self.keep_running(),
            Some(false) => {
                self.close_prompt = false;
                self.quit(ctx);
            }
            None if cancel || resp.should_close() => self.close_prompt = false,
            None => {}
        }
    }

    fn drop_overlay(&self, ctx: &egui::Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let t = ctx.animate_bool(Id::new("drop-overlay"), hovering);
        if t <= 0.0 {
            return;
        }
        let screen = ctx.screen_rect();
        let p = ctx.layer_painter(egui::LayerId::new(Order::Foreground, Id::new("drop-layer")));
        p.rect_filled(screen, 0, theme::BG.gamma_multiply(0.85 * t));
        let r = screen.shrink(24.0);
        widgets::dashed_rect(&p, r, 22.0, Stroke::new(2.0_f32, theme::ACCENT.gamma_multiply(t)));
        p.text(
            r.center() - vec2(0.0, 30.0),
            Align2::CENTER_CENTER,
            "⬇",
            widgets::font(46.0),
            theme::ACCENT_HI.gamma_multiply(t),
        );
        p.text(
            r.center() + vec2(0.0, 22.0),
            Align2::CENTER_CENTER,
            "Drop to add to your send list",
            widgets::font(20.0),
            theme::TEXT.gamma_multiply(t),
        );
        p.text(
            r.center() + vec2(0.0, 50.0),
            Align2::CENTER_CENTER,
            "Files and whole folders are both fine",
            widgets::font(13.0),
            theme::MUTED.gamma_multiply(t),
        );
    }

    fn show_toasts(&mut self, ctx: &egui::Context) {
        const LIFE: f32 = 5.0;
        self.toasts.retain(|t| t.born.elapsed().as_secs_f32() < LIFE);
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(Id::new("toasts"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-24.0, -24.0))
            .order(Order::Tooltip)
            .interactable(false)
            .show(ctx, |ui| {
                for t in &self.toasts {
                    let age = t.born.elapsed().as_secs_f32();
                    let alpha = (age / 0.18).min(1.0).min((LIFE - age) / 0.6).clamp(0.0, 1.0);
                    ui.set_opacity(alpha);
                    let color = match t.kind {
                        ToastKind::Info => theme::ACCENT,
                        ToastKind::Success => theme::SUCCESS,
                        ToastKind::Error => theme::DANGER,
                    };
                    Frame::new()
                        .fill(theme::SURFACE_HI)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER))
                        .corner_radius(12)
                        .inner_margin(Margin::symmetric(14, 11))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 8],
                            blur: 24,
                            spread: 0,
                            color: Color32::from_black_alpha(110),
                        })
                        .show(ui, |ui| {
                            ui.set_max_width(380.0);
                            ui.horizontal(|ui| {
                                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
                                ui.painter().circle_filled(pos2(dot.center().x, dot.center().y), 4.5, color);
                                ui.add(egui::Label::new(RichText::new(&t.text).size(13.5).color(theme::TEXT)).wrap());
                            });
                        });
                    ui.add_space(8.0);
                }
            });
        ctx.request_repaint_after(Duration::from_millis(40));
    }

    #[cfg(feature = "screenshot")]
    fn init_screenshot(&mut self, ctx: &egui::Context) {
        if let Ok(path) = std::env::var("SKIFF_SCREENSHOT") {
            self.page = match std::env::var("SKIFF_PAGE").as_deref() {
                Ok("transfers") => Page::Transfers,
                Ok("settings") => Page::Settings,
                _ => Page::Devices,
            };
            if let Ok(files) = std::env::var("SKIFF_COMPOSE") {
                self.compose.add(std::env::split_paths(&files).collect(), ctx);
            }
            self.shot = Some((PathBuf::from(path), Instant::now(), false));
        }
    }

    #[cfg(feature = "screenshot")]
    fn screenshot_tick(&mut self, ctx: &egui::Context) {
        let Some((path, start, requested)) = &mut self.shot else { return };
        let delay: f32 = std::env::var("SKIFF_SHOT_DELAY").ok().and_then(|s| s.parse().ok()).unwrap_or(3.0);
        if !*requested && start.elapsed().as_secs_f32() > delay {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            *requested = true;
        }
        let image = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = image {
            if let Ok(file) = std::fs::File::create(&*path) {
                let mut enc = png::Encoder::new(std::io::BufWriter::new(file), img.size[0] as u32, img.size[1] as u32);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                if let Ok(mut w) = enc.write_header() {
                    let _ = w.write_image_data(img.as_raw());
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint();
    }
}

impl eframe::App for SkiffApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.shell.set_focused(ctx.input(|i| i.viewport().focused.unwrap_or(true)));
        for r in self.shell.take_requests() {
            match r {
                Request::Quit => self.on_quit_requested(ctx),
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.on_close_requested(ctx);
        }
        self.poll(ctx);

        egui::SidePanel::left("sidebar")
            .exact_width(240.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(theme::SIDEBAR).inner_margin(Margin::symmetric(16, 22)))
            .show(ctx, |ui| self.sidebar(ui));

        egui::CentralPanel::default().frame(Frame::new().fill(theme::BG).inner_margin(Margin::symmetric(32, 26))).show(
            ctx,
            |ui| match self.page {
                Page::Devices => views::devices::show(self, ui),
                Page::Transfers => views::transfers::show(self, ui),
                Page::Settings => views::settings::show(self, ui),
            },
        );

        views::incoming::show(self, ctx);
        self.manual_dialog(ctx);
        self.close_dialog(ctx);
        self.drop_overlay(ctx);
        self.show_toasts(ctx);

        #[cfg(feature = "screenshot")]
        self.screenshot_tick(ctx);

        let busy = self.engine.has_active();
        ctx.request_repaint_after(Duration::from_millis(if busy { 100 } else { 1000 }));
    }
}
