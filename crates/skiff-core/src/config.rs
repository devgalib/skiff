// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Persistent user settings.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::protocol::DEFAULT_TRANSFER_PORT;

pub const MIN_MEMORY_MB: u64 = 64;
pub const MAX_MEMORY_MB: u64 = 64 * 1024;
pub const MAX_STREAMS: u32 = 32;
pub const CHUNK_SIZES_MB: [u32; 6] = [1, 2, 4, 8, 16, 32];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TrustedDevice {
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    /// Stable identity of this install.
    pub device_id: String,
    pub device_name: String,
    pub download_dir: PathBuf,
    /// Upper bound for transfer buffers across all transfers (MiB).
    pub memory_budget_mb: u64,
    /// Parallel TCP data streams per transfer.
    pub parallel_streams: u32,
    /// Chunk size used when sending (MiB).
    pub chunk_size_mb: u32,
    /// TCP port for incoming transfers.
    pub port: u16,
    pub auto_accept_trusted: bool,
    pub trusted: Vec<TrustedDevice>,
    /// Closing the window keeps Skiff running in the notification area (tray),
    /// still visible to others and receiving. Off: closing quits when idle.
    pub run_in_background: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            device_id: new_device_id(),
            device_name: default_device_name(),
            download_dir: default_download_dir(),
            memory_budget_mb: 512,
            parallel_streams: 4,
            chunk_size_mb: 4,
            port: DEFAULT_TRANSFER_PORT,
            auto_accept_trusted: true,
            trusted: Vec::new(),
            run_in_background: false,
        }
    }
}

impl Settings {
    pub fn default_path() -> PathBuf {
        directories::ProjectDirs::from("io.github.devgalib", "", "Skiff")
            .map(|d| d.config_dir().join("settings.json"))
            .unwrap_or_else(|| PathBuf::from("skiff-settings.json"))
    }

    /// Loads settings, falling back to defaults. A fresh install gets its file
    /// written immediately so the device id stays stable across runs. A file
    /// that exists but can't be parsed is kept as `settings.json.bak`.
    pub fn load(path: &Path) -> Self {
        let (mut s, write_back) = match std::fs::read(path) {
            Err(_) => (Settings::default(), true),
            Ok(bytes) => {
                // Editors on Windows like to add a UTF-8 byte order mark.
                let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
                match serde_json::from_slice::<Settings>(body) {
                    Ok(s) => (s, false),
                    Err(e) => {
                        tracing::warn!("{} is invalid ({e}); keeping a backup and using defaults", path.display());
                        let _ = std::fs::copy(path, path.with_extension("json.bak"));
                        (Settings::default(), true)
                    }
                }
            }
        };
        s.normalize();
        if write_back {
            let _ = s.save(path);
        }
        s
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path).with_context(|| format!("saving {}", path.display()))?;
        Ok(())
    }

    /// Clamps every value into its valid range.
    pub fn normalize(&mut self) {
        if self.device_id.trim().is_empty() {
            self.device_id = new_device_id();
        }
        self.device_name = self.device_name.trim().chars().take(48).collect();
        if self.device_name.is_empty() {
            self.device_name = default_device_name();
        }
        if self.download_dir.as_os_str().is_empty() {
            self.download_dir = default_download_dir();
        }
        self.memory_budget_mb = self.memory_budget_mb.clamp(MIN_MEMORY_MB, MAX_MEMORY_MB);
        self.parallel_streams = self.parallel_streams.clamp(1, MAX_STREAMS);
        if !CHUNK_SIZES_MB.contains(&self.chunk_size_mb) {
            self.chunk_size_mb = 4;
        }
        if self.port < 1024 {
            self.port = DEFAULT_TRANSFER_PORT;
        }
    }

    pub fn is_trusted(&self, id: &str) -> bool {
        self.trusted.iter().any(|t| t.id == id)
    }

    pub fn chunk_bytes(&self) -> u64 {
        self.chunk_size_mb as u64 * 1024 * 1024
    }

    pub fn memory_bytes(&self) -> u64 {
        self.memory_budget_mb * 1024 * 1024
    }
}

fn new_device_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn default_device_name() -> String {
    hostname::get()
        .ok()
        .map(|h| h.to_string_lossy().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "My device".into())
}

fn default_download_dir() -> PathBuf {
    directories::UserDirs::new()
        .map(|u| u.download_dir().map(Path::to_path_buf).unwrap_or_else(|| u.home_dir().join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Skiff")
}
