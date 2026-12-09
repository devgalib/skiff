// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! One Skiff per profile. Opening Skiff again (Start menu, app grid, desktop icon)
//! while it runs in the background brings the existing window back instead of
//! starting a second copy, which could not use the network ports anyway.
//!
//! The running instance listens on a loopback port and records it, with a random
//! token, in `instance.json` next to the settings file.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SHOW: &str = "SHOW";

pub struct Instance {
    file: PathBuf,
    listener: TcpListener,
    token: String,
}

/// Asks an already running Skiff to show its window. True when one answered;
/// this process should then exit.
pub fn signal_existing(settings: &Path) -> bool {
    let file = lock_path(settings);
    let Ok(text) = std::fs::read_to_string(&file) else {
        return false;
    };
    let mut parts = text.split_whitespace();
    let (Some(port), Some(token)) = (parts.next().and_then(|p| p.parse::<u16>().ok()), parts.next()) else {
        return false;
    };
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(400)) else {
        return false; // left over from a crash: nobody is listening
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    // This process was just started by the user, so it may hand the right to
    // come to the front over to the running Skiff.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
    }
    if writeln!(stream, "{SHOW} {token}").is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.trim() == "OK"
}

impl Instance {
    /// Becomes the running instance for this profile.
    pub fn claim(settings: &Path) -> Option<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
        let port = listener.local_addr().ok()?.port();
        let token = random_token();
        let file = lock_path(settings);
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&file, format!("{port} {token}\n")).ok()?;
        Some(Self { file, listener, token })
    }

    /// Calls `show` (on a background thread) each time Skiff is opened again.
    pub fn serve(&self, show: impl Fn() + Send + 'static) {
        let (Ok(listener), token) = (self.listener.try_clone(), self.token.clone()) else {
            return;
        };
        let _ = std::thread::Builder::new().name("skiff-instance".into()).spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).is_err() {
                    continue;
                }
                if line.trim() == format!("{SHOW} {token}") {
                    let _ = (&stream).write_all(b"OK\n");
                    show();
                }
            }
        });
    }
}

/// Quitting removes the lock file (after a crash it stays, and is ignored).
impl Drop for Instance {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

fn lock_path(settings: &Path) -> PathBuf {
    settings.with_file_name("instance.json")
}

fn random_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut h = RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    h.write_u32(std::process::id());
    format!("{:016x}{:016x}", h.finish(), RandomState::new().build_hasher().finish())
}
