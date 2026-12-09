// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! The engine: owns the runtime, listener, discovery and all transfers.
//! Every public method is synchronous and cheap, so a UI can call them each frame.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use parking_lot::{Mutex, RwLock};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::{Handle, Runtime};
use tokio::sync::oneshot;
use tokio::time::timeout;

use crate::budget::MemoryBudget;
use crate::config::{Settings, TrustedDevice};
use crate::discovery::{self, Discovery, Peer};
use crate::manifest::Root;
use crate::protocol::{self, DeviceInfo, Message, Platform, PROTOCOL_VERSION};
use crate::signal::Signal;
use crate::transfer::receiver::{self, Offer, RecvSession};
use crate::transfer::sender::{self, SendJob};
use crate::transfer::{Direction, Transfer, TransferStatus};
use crate::VERSION;

/// An offer waiting for the user to accept or decline.
#[derive(Clone, Debug)]
pub struct IncomingRequest {
    pub id: u64,
    pub from: DeviceInfo,
    pub ip: IpAddr,
    pub title: String,
    pub total_bytes: u64,
    pub file_count: u64,
    /// The first top-level items (up to 64).
    pub roots: Vec<Root>,
    pub root_count: usize,
    pub received_at: Instant,
}

pub(crate) struct PendingRequest {
    pub view: IncomingRequest,
    pub reply: Option<oneshot::Sender<bool>>,
}

pub(crate) struct Inner {
    settings_path: PathBuf,
    pub settings: RwLock<Settings>,
    pub device: Arc<RwLock<DeviceInfo>>,
    pub discovery: Discovery,
    transfers: RwLock<Vec<Arc<Transfer>>>,
    pub incoming: Mutex<Vec<PendingRequest>>,
    pub sessions: Mutex<HashMap<String, Arc<RecvSession>>>,
    pub send_budget: MemoryBudget,
    pub recv_budget: MemoryBudget,
    pub signal: Signal,
    /// Receive handlers that have created files on disk and not yet cleaned up.
    pub busy_receivers: AtomicUsize,
    next_id: AtomicU64,
    save_gen: AtomicU64,
    handle: Handle,
}

impl Inner {
    pub fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Relaxed)
    }

    pub fn new_transfer(
        &self,
        direction: Direction,
        peer_name: String,
        platform: Platform,
        addr: String,
        title: String,
    ) -> Arc<Transfer> {
        let t = Transfer::new(self.next_id(), direction, peer_name, platform, addr, title, self.signal.clone());
        self.transfers.write().push(t.clone());
        self.signal.fire();
        t
    }

    pub fn respond(&self, id: u64, accept: bool, trust: bool) {
        let mut list = self.incoming.lock();
        if let Some(p) = list.iter_mut().find(|p| p.view.id == id) {
            if accept && trust {
                let from = p.view.from.clone();
                let mut s = self.settings.write();
                if !s.is_trusted(&from.id) {
                    s.trusted.push(TrustedDevice { id: from.id, name: from.name });
                    let _ = s.save(&self.settings_path);
                }
            }
            if let Some(tx) = p.reply.take() {
                let _ = tx.send(accept);
            }
        }
        list.retain(|p| p.view.id != id);
        drop(list);
        self.signal.fire();
    }

    pub fn remove_request(&self, id: u64) {
        let mut list = self.incoming.lock();
        let before = list.len();
        list.retain(|p| p.view.id != id);
        if list.len() != before {
            drop(list);
            self.signal.fire();
        }
    }

    /// Persists settings shortly after the last change (sliders fire every frame).
    fn schedule_save(self: &Arc<Self>) {
        let gen = self.save_gen.fetch_add(1, Relaxed) + 1;
        let me = self.clone();
        self.handle.spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            if me.save_gen.load(Relaxed) == gen {
                let s = me.settings.read().clone();
                if let Err(e) = s.save(&me.settings_path) {
                    tracing::warn!("could not save settings: {e:#}");
                }
            }
        });
    }
}

/// Read-only access to the engine's state from any thread; see [`Engine::watch`].
#[derive(Clone)]
pub struct EngineWatch {
    inner: Arc<Inner>,
}

impl EngineWatch {
    /// All transfers, newest first.
    pub fn transfers(&self) -> Vec<Arc<Transfer>> {
        self.inner.transfers.read().iter().rev().cloned().collect()
    }

    pub fn incoming(&self) -> Vec<IncomingRequest> {
        self.inner.incoming.lock().iter().map(|p| p.view.clone()).collect()
    }

    pub fn settings(&self) -> Settings {
        self.inner.settings.read().clone()
    }
}

pub struct Engine {
    rt: Option<Runtime>,
    inner: Arc<Inner>,
    port: u16,
}

impl Engine {
    /// Starts with settings loaded from `settings_path` (or the default location).
    pub fn start(settings_path: Option<PathBuf>) -> Result<Self> {
        let path = settings_path.unwrap_or_else(Settings::default_path);
        let settings = Settings::load(&path);
        Self::start_with(path, settings)
    }

    /// Starts with explicit settings; changes made later are saved to `settings_path`.
    pub fn start_with(settings_path: PathBuf, mut settings: Settings) -> Result<Self> {
        settings.normalize();
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(threads)
            .max_blocking_threads(64)
            .thread_name("skiff-io")
            .enable_all()
            .build()
            .context("starting async runtime")?;

        let (listener, port) = rt.block_on(bind_listener(settings.port))?;
        let device = Arc::new(RwLock::new(DeviceInfo {
            id: settings.device_id.clone(),
            name: settings.device_name.clone(),
            platform: Platform::current(),
            port,
            version: VERSION.into(),
        }));
        let signal = Signal::default();
        let half = settings.memory_bytes() / 2;
        let inner = Arc::new(Inner {
            settings_path,
            discovery: Discovery::new(device.clone(), signal.clone()),
            settings: RwLock::new(settings),
            device,
            transfers: RwLock::new(Vec::new()),
            incoming: Mutex::new(Vec::new()),
            sessions: Mutex::new(HashMap::new()),
            send_budget: MemoryBudget::new(half),
            recv_budget: MemoryBudget::new(half),
            signal,
            busy_receivers: AtomicUsize::new(0),
            next_id: AtomicU64::new(1),
            save_gen: AtomicU64::new(0),
            handle: rt.handle().clone(),
        });

        rt.spawn(accept_loop(inner.clone(), listener));
        {
            let _guard = rt.enter();
            inner.discovery.start();
        }
        tracing::info!("Skiff listening on TCP {port}");
        Ok(Self { rt: Some(rt), inner, port })
    }

    /// Runs blocking work (such as a native file dialog) on the engine's blocking
    /// thread pool, inside its async runtime. On Linux the file dialogs talk to the
    /// desktop portal over D-Bus, and that code needs a runtime to be active.
    pub fn spawn_blocking(&self, f: impl FnOnce() + Send + 'static) {
        self.inner.handle.spawn_blocking(f);
    }

    /// Called (from any thread) whenever visible state changes.
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        self.inner.signal.set(Arc::new(f));
    }

    pub fn device(&self) -> DeviceInfo {
        self.inner.device.read().clone()
    }

    /// The TCP port actually in use (may differ from settings if it was taken).
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn local_addresses(&self) -> Vec<(String, Ipv4Addr)> {
        discovery::local_ipv4s()
    }

    pub fn settings(&self) -> Settings {
        self.inner.settings.read().clone()
    }

    pub fn settings_path(&self) -> &Path {
        &self.inner.settings_path
    }

    /// Applies new settings immediately and saves them in the background.
    pub fn update_settings(&self, mut new: Settings) {
        new.normalize();
        let old = self.settings();
        if new == old {
            return;
        }
        if new.device_name != old.device_name {
            self.inner.device.write().name = new.device_name.clone();
            self.inner.discovery.announce_now();
        }
        if new.memory_budget_mb != old.memory_budget_mb {
            let half = new.memory_bytes() / 2;
            self.inner.send_budget.resize(half, &self.inner.handle);
            self.inner.recv_budget.resize(half, &self.inner.handle);
        }
        *self.inner.settings.write() = new;
        self.inner.schedule_save();
        self.inner.signal.fire();
    }

    pub fn peers(&self) -> Vec<Peer> {
        self.inner.discovery.peers()
    }

    pub fn discovery_error(&self) -> Option<String> {
        self.inner.discovery.error()
    }

    pub fn scan(&self) {
        self.inner.discovery.scan();
    }

    /// Adds a device by address; returns its peer id.
    pub fn add_manual_peer(&self, addr: SocketAddr) -> String {
        self.inner.discovery.add_manual(addr)
    }

    pub fn forget_peer(&self, id: &str) {
        self.inner.discovery.remove(id);
    }

    /// Starts sending files and/or folders to a peer. Returns the transfer id.
    pub fn send(&self, peer: &Peer, paths: Vec<PathBuf>) -> u64 {
        self.send_to(peer.addr(), &peer.info.name, peer.info.platform, paths)
    }

    pub fn send_to(&self, addr: SocketAddr, name: &str, platform: Platform, paths: Vec<PathBuf>) -> u64 {
        let s = self.settings();
        let title = match paths.as_slice() {
            [one] => one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            many => format!("{} items", many.len()),
        };
        let t = self.inner.new_transfer(Direction::Send, name.to_string(), platform, addr.to_string(), title);
        let job = SendJob {
            transfer: t.clone(),
            target: addr,
            paths,
            me: self.device(),
            streams: s.parallel_streams,
            chunk_size: s.chunk_bytes(),
            budget: self.inner.send_budget.clone(),
        };
        self.inner.handle.spawn(sender::run(job));
        t.id
    }

    /// All transfers, newest first.
    pub fn transfers(&self) -> Vec<Arc<Transfer>> {
        self.inner.transfers.read().iter().rev().cloned().collect()
    }

    pub fn transfer(&self, id: u64) -> Option<Arc<Transfer>> {
        self.inner.transfers.read().iter().find(|t| t.id == id).cloned()
    }

    pub fn has_active(&self) -> bool {
        self.inner.transfers.read().iter().any(|t| t.is_active())
    }

    pub fn incoming(&self) -> Vec<IncomingRequest> {
        self.inner.incoming.lock().iter().map(|p| p.view.clone()).collect()
    }

    /// A cloneable, read-only view for other threads, such as a tray icon that
    /// follows progress while the window is hidden.
    pub fn watch(&self) -> EngineWatch {
        EngineWatch { inner: self.inner.clone() }
    }

    /// Accepts or declines an incoming request. `trust` remembers the sender.
    pub fn respond(&self, id: u64, accept: bool, trust: bool) {
        self.inner.respond(id, accept, trust);
    }

    pub fn pause(&self, id: u64) {
        if let Some(t) = self.transfer(id) {
            if t.set_paused(true) {
                t.send_ctrl(Message::Pause);
            }
        }
    }

    pub fn resume(&self, id: u64) {
        if let Some(t) = self.transfer(id) {
            if t.set_paused(false) {
                t.send_ctrl(Message::Resume);
            }
        }
    }

    pub fn cancel(&self, id: u64) {
        if let Some(t) = self.transfer(id) {
            if t.status().is_finished() {
                return;
            }
            t.send_ctrl(Message::Cancel { reason: format!("Cancelled by {}", self.device().name) });
            t.set_status(TransferStatus::Cancelled("Cancelled by you".into()));
            t.cancel.cancel();
        }
    }

    /// Removes a finished transfer from the list.
    pub fn remove(&self, id: u64) {
        self.inner.transfers.write().retain(|t| t.id != id || t.is_active());
        self.inner.signal.fire();
    }

    pub fn clear_finished(&self) {
        self.inner.transfers.write().retain(|t| t.is_active());
        self.inner.signal.fire();
    }

    pub fn trust_device(&self, id: &str, name: &str) {
        let mut s = self.settings();
        if !s.is_trusted(id) {
            s.trusted.push(TrustedDevice { id: id.into(), name: name.into() });
            self.update_settings(s);
        }
    }

    pub fn untrust_device(&self, id: &str) {
        let mut s = self.settings();
        s.trusted.retain(|t| t.id != id);
        self.update_settings(s);
    }

    /// Bytes of transfer buffers currently held / allowed.
    pub fn memory_usage(&self) -> (u64, u64) {
        let used = self.inner.send_budget.in_use_bytes() + self.inner.recv_budget.in_use_bytes();
        let total = self.inner.send_budget.total_bytes() + self.inner.recv_budget.total_bytes();
        (used, total)
    }

    /// Cancels active transfers and tells peers we are leaving.
    pub fn shutdown(&self) {
        let mut cancelled = false;
        for t in self.transfers() {
            if t.is_active() {
                self.cancel(t.id);
                cancelled = true;
            }
        }
        if cancelled {
            // Let the control writers deliver the cancel message to peers, and
            // give receivers time to delete their partial files.
            std::thread::sleep(Duration::from_millis(300));
            let deadline = Instant::now() + Duration::from_secs(5);
            while self.inner.busy_receivers.load(Relaxed) > 0 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        self.inner.discovery.bye();
        let s = self.settings();
        let _ = s.save(&self.inner.settings_path);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
        if let Some(rt) = self.rt.take() {
            // Give cancel messages a moment to reach peers.
            rt.shutdown_timeout(Duration::from_millis(400));
        }
    }
}

async fn bind_listener(port: u16) -> Result<(TcpListener, u16)> {
    let listener = match TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("port {port} unavailable ({e}); using a random port");
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await.context("opening a TCP port")?
        }
    };
    let port = listener.local_addr()?.port();
    Ok((listener, port))
}

async fn accept_loop(inner: Arc<Inner>, listener: TcpListener) {
    loop {
        match listener.accept().await {
            Ok((sock, addr)) => {
                let _ = sock.set_nodelay(true);
                tokio::spawn(dispatch(inner.clone(), sock, addr.ip()));
            }
            Err(e) => {
                tracing::warn!("accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
}

/// The first frame decides what a connection is: a new offer or a data stream.
async fn dispatch(inner: Arc<Inner>, mut sock: TcpStream, ip: IpAddr) {
    let first = match timeout(Duration::from_secs(15), protocol::read_msg(&mut sock)).await {
        Ok(Ok(m)) => m,
        _ => return,
    };
    match first {
        Message::Offer { proto, session, sender, manifest, max_streams, chunk_size } => {
            if proto != PROTOCOL_VERSION {
                let reason = "Incompatible Skiff version; please update both devices".to_string();
                let _ = protocol::write_msg(&mut sock, &Message::Decline { reason }).await;
                return;
            }
            let offer = Offer { session, sender, manifest, max_streams, chunk_size };
            receiver::handle_offer(inner, sock, ip, offer).await;
        }
        Message::DataHello { session, token } => {
            let sess = inner.sessions.lock().get(&session).cloned();
            if let Some(sess) = sess {
                if sess.token == token {
                    receiver::handle_data(sess, sock).await;
                }
            }
        }
        _ => {}
    }
}
