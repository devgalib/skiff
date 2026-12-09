// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Running in the background. Transfers belong to the engine, not to the
//! window, so the window can go away while they finish:
//!
//! - a notification-area (tray) icon that shows live progress on the icon, in
//!   its tooltip and menu, and brings the window back;
//! - the taskbar button's progress bar on Windows;
//! - system notifications when a transfer finishes, fails, or someone wants to
//!   send while the window is hidden or in the background;
//! - [`Shell`], which hides and shows the window from any thread (the tray, a
//!   second launch of Skiff, a notification click).

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use eframe::egui;
use skiff_core::{fmt, Direction, EngineWatch, TransferStatus};

#[cfg(target_os = "linux")]
#[path = "tray_linux.rs"]
mod tray;
#[cfg(windows)]
#[path = "tray_windows.rs"]
mod tray;

/// What the tray shows; rebuilt by the watcher when something visible changes.
#[derive(Clone, PartialEq)]
pub struct TrayView {
    /// First tooltip line ("Skiff" or "Sending photo.jpg").
    pub title: String,
    /// Second tooltip line, also the status line of the menu.
    pub detail: String,
    /// Overall progress 0..=1 while anything is moving.
    pub progress: Option<f32>,
    pub paused: bool,
    /// Exact byte counts for the taskbar progress bar.
    pub bytes: Option<(u64, u64)>,
}

/// A notification-area icon on this platform.
pub trait Tray: Send + Sync {
    fn update(&self, view: &TrayView);
    /// A system notification; clicking it opens Skiff.
    fn notify(&self, title: &str, body: &str);
    /// Takes the icon away (on quit), so no stale icon is left behind.
    fn remove(&self) {}
}

pub enum Request {
    /// "Quit Skiff" in the tray menu.
    Quit,
}

pub struct Shell {
    ctx: egui::Context,
    /// False while the window is hidden in the notification area.
    visible: AtomicBool,
    focused: AtomicBool,
    requests: Mutex<Vec<Request>>,
    tray: OnceLock<Box<dyn Tray>>,
    /// Told once per run that closing left Skiff running.
    told_hidden: AtomicBool,
    #[cfg(windows)]
    hwnd: std::sync::atomic::AtomicIsize,
}

impl Shell {
    pub fn new(ctx: egui::Context) -> Arc<Self> {
        Arc::new(Self {
            ctx,
            visible: AtomicBool::new(true),
            focused: AtomicBool::new(true),
            requests: Mutex::new(Vec::new()),
            tray: OnceLock::new(),
            told_hidden: AtomicBool::new(false),
            #[cfg(windows)]
            hwnd: std::sync::atomic::AtomicIsize::new(0),
        })
    }

    /// The native window, so it can be shown while eframe is not drawing it.
    #[cfg(windows)]
    pub fn set_native_window(&self, cc: &eframe::CreationContext<'_>) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(h) = cc.window_handle() {
            if let RawWindowHandle::Win32(w) = h.as_raw() {
                self.hwnd.store(w.hwnd.get(), Relaxed);
            }
        }
    }

    /// Starts the tray icon and the watcher thread. Without a tray (a Linux
    /// desktop with no StatusNotifier host), closing minimizes instead.
    pub fn start(self: &Arc<Self>, watch: EngineWatch) {
        if let Some(t) = tray::start(self.clone()) {
            let _ = self.tray.set(t);
        }
        let shell = self.clone();
        let _ = std::thread::Builder::new().name("skiff-tray-watch".into()).spawn(move || watcher(shell, watch));
    }

    pub fn has_tray(&self) -> bool {
        self.tray.get().is_some()
    }

    pub fn is_visible(&self) -> bool {
        self.visible.load(Relaxed)
    }

    /// Called every frame with the window's focus, for deciding on notifications.
    pub fn set_focused(&self, focused: bool) {
        self.focused.store(focused, Relaxed);
    }

    /// Brings the window back: restored, on top, focused. Any thread.
    pub fn show_window(&self) {
        self.visible.store(true, Relaxed);
        #[cfg(windows)]
        tray::show_native(self.hwnd.load(Relaxed));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        self.ctx.request_repaint();
    }

    /// Hides the window into the notification area (or minimizes it when there
    /// is none). Transfers carry on. UI thread.
    pub fn hide_window(&self, active: usize) {
        if !self.has_tray() {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            return;
        }
        self.visible.store(false, Relaxed);
        self.focused.store(false, Relaxed);
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        if !self.told_hidden.swap(true, Relaxed) {
            let body = if active > 0 {
                format!(
                    "{} still running. Skiff is in the notification area; click its icon to open it.",
                    fmt::count(active as u64, "transfer is", "transfers are")
                )
            } else {
                "Skiff is in the notification area, ready to receive. Click its icon to open it.".to_string()
            };
            self.notify("Skiff is still running", &body);
        }
    }

    /// From the tray menu: the window handles it (asking first if busy).
    pub fn request_quit(&self) {
        self.requests.lock().unwrap_or_else(|e| e.into_inner()).push(Request::Quit);
        self.show_window();
    }

    pub fn take_requests(&self) -> Vec<Request> {
        std::mem::take(&mut *self.requests.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Before the process exits.
    pub fn remove_tray(&self) {
        if let Some(t) = self.tray.get() {
            t.remove();
        }
    }

    pub fn notify(&self, title: &str, body: &str) {
        if let Some(t) = self.tray.get() {
            t.notify(title, body);
        }
    }

    /// The user is not looking at Skiff: hidden, minimized or behind other windows.
    fn away(&self) -> bool {
        !self.visible.load(Relaxed) || !self.focused.load(Relaxed)
    }
}

/// Follows the engine from its own thread, so the tray stays current and
/// notifications arrive while the window is hidden (and not drawing).
fn watcher(shell: Arc<Shell>, watch: EngineWatch) {
    let mut last: Option<TrayView> = None;
    let mut finished: HashSet<u64> = watch.transfers().iter().filter(|t| !t.is_active()).map(|t| t.id).collect();
    let mut asked: HashSet<u64> = HashSet::new();
    loop {
        let transfers = watch.transfers();
        let active: Vec<_> = transfers.iter().filter(|t| t.is_active()).collect();

        let view = if active.is_empty() {
            TrayView {
                title: "Skiff".into(),
                detail: format!("Ready to receive as {}", watch.settings().device_name),
                progress: None,
                paused: false,
                bytes: None,
            }
        } else {
            let total: u64 = active.iter().map(|t| t.total_bytes()).sum();
            let done: u64 = active.iter().map(|t| t.bytes_done()).sum::<u64>().min(total);
            let speed: f64 = active.iter().map(|t| t.speed()).sum();
            let paused = active.iter().all(|t| t.status() == TransferStatus::Paused);
            let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
            let pct = (frac * 100.0).floor() as u32;
            let title = if active.len() == 1 {
                let t = active[0];
                let verb = match (t.status(), t.direction) {
                    (TransferStatus::Paused, _) => "Paused:",
                    (TransferStatus::WaitingForAccept, _) => "Waiting to send",
                    (TransferStatus::Connecting | TransferStatus::Preparing, _) => "Connecting:",
                    (TransferStatus::Finalizing, _) => "Finishing",
                    (_, Direction::Send) => "Sending",
                    (_, Direction::Receive) => "Receiving",
                };
                format!("{verb} {}", t.title())
            } else {
                format!("{} transfers", active.len())
            };
            let mut detail = format!("{pct}% · {} of {}", fmt::bytes(done), fmt::bytes(total));
            if !paused && speed >= 1.0 {
                detail.push_str(&format!(" · {}", fmt::speed(speed)));
                let left = total.saturating_sub(done) as f64 / speed;
                if left.is_finite() {
                    detail.push_str(&format!(" · {} left", fmt::duration(Duration::from_secs_f64(left))));
                }
            }
            TrayView { title, detail, progress: Some(frac), paused, bytes: Some((done, total)) }
        };
        if last.as_ref() != Some(&view) {
            if let Some(t) = shell.tray.get() {
                t.update(&view);
            }
            last = Some(view);
        }

        for t in &transfers {
            if t.is_active() || !finished.insert(t.id) || !shell.away() {
                continue;
            }
            let name = t.title();
            let (title, body) = match (t.status(), t.direction) {
                (TransferStatus::Completed, Direction::Send) => {
                    (format!("Sent {name}"), format!("{} to {}", fmt::bytes(t.total_bytes()), t.peer_name))
                }
                (TransferStatus::Completed, Direction::Receive) => (
                    format!("Received {name}"),
                    format!("{} from {}, saved in your download folder", fmt::bytes(t.total_bytes()), t.peer_name),
                ),
                (TransferStatus::Declined(_), _) => (format!("{} declined {name}", t.peer_name), String::new()),
                (TransferStatus::Failed(e), _) => (format!("{name} failed"), e),
                (TransferStatus::Cancelled(r), _) => (format!("{name} stopped"), r),
                _ => continue,
            };
            shell.notify(&title, &body);
        }

        for req in watch.incoming() {
            if !asked.insert(req.id) {
                continue;
            }
            if shell.away() {
                shell.notify(
                    &format!("{} wants to send you files", req.from.name),
                    &format!("{} · {}. Open Skiff to accept or decline.", req.title, fmt::bytes(req.total_bytes)),
                );
            }
            // The answer is given in the window, so bring it up (without the
            // window, nobody could accept).
            if !shell.is_visible() {
                shell.show_window();
            }
        }

        std::thread::sleep(Duration::from_millis(if active.is_empty() { 1000 } else { 500 }));
    }
}

/// The app icon with a progress bar across its foot, for the tray.
pub fn tray_icon(size: u32, view: &TrayView) -> Vec<u8> {
    let mut px = crate::icon::render(size);
    let Some(frac) = view.progress else {
        return px;
    };
    let s = size as f32;
    let (x0, x1) = (s * 0.04, s * 0.96);
    let (y0, y1) = (s * 0.76, s * 0.98);
    let fill_to = x0 + (x1 - x0) * frac.clamp(0.0, 1.0);
    let fill = if view.paused { [255u8, 180, 84] } else { [255u8, 255, 255] };
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            if fx < x0 || fx > x1 || fy < y0 || fy > y1 {
                continue;
            }
            let i = ((y * size + x) * 4) as usize;
            // A dark track with a 1px edge so the bar reads on any taskbar color.
            let edge = fx < x0 + 1.0 || fx > x1 - 1.0 || fy < y0 + 1.0 || fy > y1 - 1.0;
            let c = if edge {
                [12u8, 16, 28]
            } else if fx <= fill_to {
                fill
            } else {
                [40u8, 48, 70]
            };
            px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    px
}
