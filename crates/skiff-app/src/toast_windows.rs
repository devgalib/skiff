// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Windows toast notifications under Skiff's own name and icon, kept in the
//! Action Center. A desktop (non-Store) app gets them by registering an app
//! identity under HKCU: no administrator rights, nothing outside the user's
//! profile. Clicking a toast opens Skiff while it runs.

use std::sync::Arc;

use windows::core::HSTRING;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastNotifier};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

use crate::background::Shell;

const AUMID: &str = "io.github.devgalib.Skiff";

pub struct Toasts {
    notifier: ToastNotifier,
    shell: Arc<Shell>,
    /// Shown toasts stay alive here so their click handler keeps working.
    recent: Vec<ToastNotification>,
}

impl Toasts {
    /// Registers the app identity and opens a notifier. Call on an STA thread.
    pub fn new(shell: Arc<Shell>) -> Option<Self> {
        register();
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID)).ok()?;
        Some(Self { notifier, shell, recent: Vec::new() })
    }

    pub fn show(&mut self, title: &str, body: &str) -> bool {
        let xml = format!(
            r#"<toast launch="open"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
            escape(title),
            escape(body)
        );
        let shown = (|| -> windows::core::Result<ToastNotification> {
            let doc = XmlDocument::new()?;
            doc.LoadXml(&HSTRING::from(xml))?;
            let toast = ToastNotification::CreateToastNotification(&doc)?;
            let shell = self.shell.clone();
            toast.Activated(&TypedEventHandler::new(move |_, _| {
                shell.show_window();
                Ok(())
            }))?;
            self.notifier.Show(&toast)?;
            Ok(toast)
        })();
        match shown {
            Ok(t) => {
                self.recent.push(t);
                if self.recent.len() > 8 {
                    self.recent.remove(0);
                }
                true
            }
            Err(_) => false,
        }
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// HKCU\Software\Classes\AppUserModelId\io.github.devgalib.Skiff: the name and
/// icon Windows shows on Skiff's notifications.
fn register() {
    let icon = icon_file();
    let key = wide(&format!(r"Software\Classes\AppUserModelId\{AUMID}"));
    unsafe {
        let mut h: HKEY = std::ptr::null_mut();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut h,
            std::ptr::null_mut(),
        ) != 0
        {
            return;
        }
        let set = |name: &str, value: &str| {
            let n = wide(name);
            let v = wide(value);
            RegSetValueExW(h, n.as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32);
        };
        set("DisplayName", "Skiff");
        if let Some(icon) = icon {
            set("IconUri", &icon.to_string_lossy());
        }
        RegCloseKey(h);
    }
}

/// Writes the app icon as a PNG under %LOCALAPPDATA%\Skiff for the toasts.
fn icon_file() -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Skiff");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("notification-icon.png");
    std::fs::write(&path, png(&crate::icon::render(96), 96)).ok()?;
    Some(path)
}

/// A minimal RGBA PNG (stored, uncompressed deflate): small icon, no encoder needed.
fn png(rgba: &[u8], size: u32) -> Vec<u8> {
    let mut raw = Vec::with_capacity((size * (size * 4 + 1)) as usize);
    for row in rgba.chunks_exact((size * 4) as usize) {
        raw.push(0); // filter: none
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(b) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    for (kind, data) in [(b"IHDR", ihdr), (b"IDAT", z), (b"IEND", Vec::new())] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(&data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in bytes {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
