// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Shared state of one transfer (either direction), read by the UI every frame.

pub(crate) mod receiver;
pub(crate) mod sender;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Mutex, RwLock};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::protocol::{Message, Platform};
use crate::signal::Signal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Send,
    Receive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferStatus {
    Preparing,
    Connecting,
    WaitingForAccept,
    Transferring,
    Paused,
    Finalizing,
    Completed,
    Declined(String),
    Failed(String),
    Cancelled(String),
}

impl TransferStatus {
    pub fn is_finished(&self) -> bool {
        matches!(self, Self::Completed | Self::Declined(_) | Self::Failed(_) | Self::Cancelled(_))
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Preparing => "Preparing",
            Self::Connecting => "Connecting",
            Self::WaitingForAccept => "Waiting for approval",
            Self::Transferring => "Transferring",
            Self::Paused => "Paused",
            Self::Finalizing => "Finishing",
            Self::Completed => "Completed",
            Self::Declined(_) => "Declined",
            Self::Failed(_) => "Failed",
            Self::Cancelled(_) => "Cancelled",
        }
    }

    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Declined(s) | Self::Failed(s) | Self::Cancelled(s) if !s.is_empty() => Some(s),
            _ => None,
        }
    }
}

pub struct Transfer {
    pub id: u64,
    pub direction: Direction,
    pub peer_name: String,
    pub peer_platform: Platform,
    pub peer_addr: String,
    title: RwLock<String>,
    total_bytes: AtomicU64,
    file_count: AtomicU64,
    pub(crate) bytes_done: AtomicU64,
    pub(crate) files_done: AtomicU64,
    pub(crate) streams: AtomicU32,
    status: RwLock<TransferStatus>,
    started: RwLock<Option<Instant>>,
    ended: RwLock<Option<Instant>>,
    current: RwLock<String>,
    location: RwLock<Option<PathBuf>>,
    meter: Mutex<SpeedMeter>,
    pub(crate) cancel: CancellationToken,
    paused: watch::Sender<bool>,
    ctrl: Mutex<Option<mpsc::UnboundedSender<Message>>>,
    signal: Signal,
}

impl Transfer {
    pub(crate) fn new(
        id: u64,
        direction: Direction,
        peer_name: String,
        peer_platform: Platform,
        peer_addr: String,
        title: String,
        signal: Signal,
    ) -> Arc<Self> {
        let (paused, _) = watch::channel(false);
        Arc::new(Self {
            id,
            direction,
            peer_name,
            peer_platform,
            peer_addr,
            title: RwLock::new(title),
            total_bytes: AtomicU64::new(0),
            file_count: AtomicU64::new(0),
            bytes_done: AtomicU64::new(0),
            files_done: AtomicU64::new(0),
            streams: AtomicU32::new(0),
            status: RwLock::new(TransferStatus::Preparing),
            started: RwLock::new(None),
            ended: RwLock::new(None),
            current: RwLock::new(String::new()),
            location: RwLock::new(None),
            meter: Mutex::new(SpeedMeter::new()),
            cancel: CancellationToken::new(),
            paused,
            ctrl: Mutex::new(None),
            signal,
        })
    }

    // ----- read side (UI) -----

    pub fn title(&self) -> String {
        self.title.read().clone()
    }
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes.load(Relaxed)
    }
    pub fn file_count(&self) -> u64 {
        self.file_count.load(Relaxed)
    }
    pub fn bytes_done(&self) -> u64 {
        self.bytes_done.load(Relaxed).min(self.total_bytes())
    }
    pub fn files_done(&self) -> u64 {
        self.files_done.load(Relaxed).min(self.file_count())
    }
    pub fn streams(&self) -> u32 {
        self.streams.load(Relaxed)
    }
    pub fn status(&self) -> TransferStatus {
        self.status.read().clone()
    }
    pub fn current_file(&self) -> String {
        self.current.read().clone()
    }
    /// Where received files were saved.
    pub fn location(&self) -> Option<PathBuf> {
        self.location.read().clone()
    }

    pub fn progress(&self) -> f32 {
        let total = self.total_bytes();
        if total == 0 {
            return if self.status() == TransferStatus::Completed { 1.0 } else { 0.0 };
        }
        (self.bytes_done() as f64 / total as f64).clamp(0.0, 1.0) as f32
    }

    /// Smoothed current speed in bytes per second.
    pub fn speed(&self) -> f64 {
        let active = matches!(self.status(), TransferStatus::Transferring | TransferStatus::Finalizing);
        self.meter.lock().sample(self.bytes_done(), active)
    }

    pub fn eta(&self) -> Option<Duration> {
        let speed = self.speed();
        (speed >= 1.0).then(|| {
            let left = self.total_bytes().saturating_sub(self.bytes_done());
            Duration::from_secs_f64(left as f64 / speed)
        })
    }

    /// Time spent moving data (from approval to the end).
    pub fn elapsed(&self) -> Duration {
        match *self.started.read() {
            None => Duration::ZERO,
            Some(s) => self.ended.read().unwrap_or_else(Instant::now).saturating_duration_since(s),
        }
    }

    pub fn average_speed(&self) -> f64 {
        let secs = self.elapsed().as_secs_f64();
        if secs > 0.0 {
            self.bytes_done() as f64 / secs
        } else {
            0.0
        }
    }

    pub fn is_active(&self) -> bool {
        !self.status().is_finished()
    }

    // ----- write side (engine) -----

    pub(crate) fn set_meta(&self, title: String, total: u64, files: u64) {
        *self.title.write() = title;
        self.total_bytes.store(total, Relaxed);
        self.file_count.store(files, Relaxed);
        self.signal.fire();
    }

    pub(crate) fn set_location(&self, p: PathBuf) {
        *self.location.write() = Some(p);
    }

    pub(crate) fn set_current(&self, s: &str) {
        if *self.current.read() != s {
            *self.current.write() = s.to_string();
        }
    }

    pub(crate) fn mark_started(&self) {
        let mut st = self.started.write();
        if st.is_none() {
            *st = Some(Instant::now());
        }
        self.meter.lock().reset(self.bytes_done());
    }

    /// Updates the status. A finished status is final and never overwritten.
    pub(crate) fn set_status(&self, s: TransferStatus) -> bool {
        {
            let mut cur = self.status.write();
            if cur.is_finished() || *cur == s {
                return false;
            }
            if s.is_finished() {
                *self.ended.write() = Some(Instant::now());
            }
            *cur = s;
        }
        self.signal.fire();
        true
    }

    pub(crate) fn add_bytes(&self, n: u64) {
        self.bytes_done.fetch_add(n, Relaxed);
    }

    pub(crate) fn set_bytes(&self, n: u64) {
        self.bytes_done.store(n, Relaxed);
    }

    pub(crate) fn attach_ctrl(&self, tx: mpsc::UnboundedSender<Message>) {
        *self.ctrl.lock() = Some(tx);
    }

    pub(crate) fn detach_ctrl(&self) {
        self.ctrl.lock().take();
    }

    /// Queues a control message to the peer (no-op if not connected).
    pub(crate) fn send_ctrl(&self, m: Message) {
        if let Some(tx) = self.ctrl.lock().as_ref() {
            let _ = tx.send(m);
        }
    }

    /// Pauses or resumes. Only meaningful while data is moving.
    pub(crate) fn set_paused(&self, paused: bool) -> bool {
        {
            let mut st = self.status.write();
            match (&*st, paused) {
                (TransferStatus::Transferring, true) => *st = TransferStatus::Paused,
                (TransferStatus::Paused, false) => *st = TransferStatus::Transferring,
                _ => return false,
            }
        }
        self.paused.send_replace(paused);
        self.signal.fire();
        true
    }

    /// Waits while paused. Returns `false` if the transfer was cancelled.
    pub(crate) async fn wait_unpaused(&self) -> bool {
        let mut rx = self.paused.subscribe();
        loop {
            if self.cancel.is_cancelled() {
                return false;
            }
            if !*rx.borrow_and_update() {
                return true;
            }
            tokio::select! {
                r = rx.changed() => if r.is_err() { return false },
                _ = self.cancel.cancelled() => return false,
            }
        }
    }
}

struct SpeedMeter {
    at: Instant,
    bytes: u64,
    rate: f64,
}

impl SpeedMeter {
    fn new() -> Self {
        Self { at: Instant::now(), bytes: 0, rate: 0.0 }
    }

    fn reset(&mut self, bytes: u64) {
        *self = Self { at: Instant::now(), bytes, rate: 0.0 };
    }

    fn sample(&mut self, bytes: u64, active: bool) -> f64 {
        let now = Instant::now();
        let dt = now.duration_since(self.at).as_secs_f64();
        if dt >= 0.5 {
            let inst = bytes.saturating_sub(self.bytes) as f64 / dt;
            self.rate = if self.rate == 0.0 { inst } else { self.rate * 0.6 + inst * 0.4 };
            self.at = now;
            self.bytes = bytes;
        }
        if active {
            self.rate
        } else {
            0.0
        }
    }
}
