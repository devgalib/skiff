// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Linux notification-area icon over D-Bus (StatusNotifierItem: KDE Plasma,
//! Xfce, Cinnamon, MATE, Budgie, and GNOME with the AppIndicator extension that
//! Fedora, Ubuntu and others ship), and freedesktop notifications. Pure Rust,
//! no GTK: nothing to install besides Skiff.

use std::sync::Arc;
use std::time::Duration;

use super::{Shell, Tray, TrayView};

struct SkiffTray {
    shell: Arc<Shell>,
    view: TrayView,
}

impl ksni::Tray for SkiffTray {
    // A click on the icon opens Skiff; the menu is on right click.
    const MENU_ON_ACTIVATE: bool = false;

    fn id(&self) -> String {
        "io.github.devgalib.Skiff".into()
    }

    fn title(&self) -> String {
        "Skiff".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::Communications
    }

    fn status(&self) -> ksni::Status {
        if self.view.progress.is_some() {
            ksni::Status::Active
        } else {
            ksni::Status::Passive
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [22u32, 32, 48, 64].iter().map(|&s| argb_icon(s, &self.view)).collect()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: if self.view.progress.is_some() { self.view.title.clone() } else { "Skiff".into() },
            description: self.view.detail.clone(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.shell.show_window();
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        let status = if self.view.progress.is_some() {
            format!("{} · {}", self.view.title, self.view.detail)
        } else {
            self.view.detail.clone()
        };
        vec![
            StandardItem {
                label: "Open Skiff".into(),
                activate: Box::new(|t: &mut Self| t.shell.show_window()),
                ..Default::default()
            }
            .into(),
            StandardItem { label: status, enabled: false, ..Default::default() }.into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: "Quit Skiff".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|t: &mut Self| t.shell.request_quit()),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// StatusNotifierItem pixmaps are ARGB32 in network byte order.
fn argb_icon(size: u32, view: &TrayView) -> ksni::Icon {
    let rgba = super::tray_icon(size, view);
    let data = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
    ksni::Icon { width: size as i32, height: size as i32, data }
}

pub struct LinuxTray {
    rt: tokio::runtime::Runtime,
    handle: ksni::Handle<SkiffTray>,
    shell: Arc<Shell>,
}

impl Tray for LinuxTray {
    fn update(&self, view: &TrayView) {
        let view = view.clone();
        let handle = self.handle.clone();
        self.rt.spawn(async move {
            handle.update(move |t: &mut SkiffTray| t.view = view).await;
        });
    }

    fn notify(&self, title: &str, body: &str) {
        let (title, body) = (title.to_string(), body.to_string());
        let shell = self.shell.clone();
        // Waiting for the click blocks, so each notification gets a short-lived thread.
        let _ = std::thread::Builder::new().name("skiff-notify".into()).spawn(move || {
            let shown = notify_rust::Notification::new()
                .appname("Skiff")
                .summary(&title)
                .body(&body)
                .icon("io.github.devgalib.Skiff")
                .action("default", "Open Skiff")
                .timeout(notify_rust::Timeout::Milliseconds(8000))
                .show();
            if let Ok(n) = shown {
                n.wait_for_action(|action| {
                    if action == "default" {
                        shell.show_window();
                    }
                });
            }
        });
    }
}

pub fn start(shell: Arc<Shell>) -> Option<Box<dyn Tray>> {
    use ksni::TrayMethods;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .thread_name("skiff-tray")
        .build()
        .ok()?;
    let tray = SkiffTray {
        shell: shell.clone(),
        view: TrayView {
            title: "Skiff".into(),
            detail: "Ready to receive".into(),
            progress: None,
            paused: false,
            bytes: None,
        },
    };
    let handle = rt.block_on(async {
        // No StatusNotifier host (plain GNOME): no icon, closing minimizes.
        match tokio::time::timeout(Duration::from_secs(3), tray.spawn()).await {
            Ok(Ok(h)) => Some(h),
            Ok(Err(_)) | Err(_) => None,
        }
    })?;
    Some(Box::new(LinuxTray { rt, handle, shell }))
}
