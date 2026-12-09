// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Receiving side.
//!
//! Files are written to `<name>.skiffpart` with positioned writes (chunks from
//! different streams land at their own offsets) and renamed when complete.
//! Each chunk is verified with xxh3 before it is written. Incomplete parts are
//! removed when a transfer fails or is cancelled.

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use parking_lot::{Mutex, RwLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, Notify};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use super::{Direction, Transfer, TransferStatus};
use crate::budget::MemoryBudget;
use crate::engine::{IncomingRequest, Inner, PendingRequest};
use crate::fsio;
use crate::manifest::{self, Manifest};
use crate::protocol::{self, chunk_hash, ChunkHeader, ChunkRef, DeviceInfo, Message, MAX_CHUNK};

const DECISION_TIMEOUT: Duration = Duration::from_secs(280);
const MAX_REPAIR_ROUNDS: u32 = 4;

struct FileSlot {
    dest: PathBuf,
    part: PathBuf,
    size: u64,
    name: String,
    received: AtomicU64,
    complete: AtomicBool,
}

pub(crate) struct RecvSession {
    pub transfer: Arc<Transfer>,
    pub token: String,
    files: Vec<Option<FileSlot>>,
    /// Top-level folders this transfer created (pruned if it fails).
    folders: Vec<PathBuf>,
    chunk: u64,
    handles: Mutex<HashMap<u32, Arc<File>>>,
    /// Disk writes hold this for reading; cleanup takes it for writing and sets
    /// it, so no write can start (and re-create a part file) after cleanup.
    closed: RwLock<bool>,
    done: Mutex<HashSet<(u32, u64)>>,
    remaining: AtomicU64,
    active: AtomicU32,
    budget: MemoryBudget,
    failure: Mutex<Option<String>>,
    failed: Notify,
}

pub(crate) struct Offer {
    pub session: String,
    pub sender: DeviceInfo,
    pub manifest: Manifest,
    pub max_streams: u32,
    pub chunk_size: u64,
}

/// Handles an incoming offer: asks the user, then runs the control connection.
pub(crate) async fn handle_offer(inner: Arc<Inner>, mut sock: TcpStream, ip: IpAddr, offer: Offer) {
    let Offer { session, sender, manifest, max_streams, chunk_size } = offer;
    if chunk_size == 0 || chunk_size > MAX_CHUNK as u64 {
        let _ = protocol::write_msg(&mut sock, &Message::Decline { reason: "Unsupported chunk size".into() }).await;
        return;
    }

    // 1. Ask (or auto-accept a trusted device).
    let (tx, rx) = oneshot::channel();
    let req_id = inner.next_id();
    let view = IncomingRequest {
        id: req_id,
        from: sender.clone(),
        ip,
        title: manifest.title(),
        total_bytes: manifest.total_bytes,
        file_count: manifest.file_count,
        roots: manifest.roots.iter().take(64).cloned().collect(),
        root_count: manifest.roots.len(),
        received_at: Instant::now(),
    };
    let auto = {
        let s = inner.settings.read();
        s.auto_accept_trusted && s.is_trusted(&sender.id)
    };
    inner.incoming.lock().push(PendingRequest { view, reply: Some(tx) });
    inner.signal.fire();
    if auto {
        inner.respond(req_id, true, false);
    }
    let accepted = tokio::select! {
        d = rx => d.unwrap_or(false),
        _ = protocol::read_msg(&mut sock) => {
            // The sender gave up (or cancelled) while we were deciding.
            inner.remove_request(req_id);
            return;
        }
        _ = sleep(DECISION_TIMEOUT) => false,
    };
    inner.remove_request(req_id);
    if !accepted {
        let reason = format!("{} declined the transfer", inner.device.read().name);
        let _ = protocol::write_msg(&mut sock, &Message::Decline { reason }).await;
        return;
    }

    // 2. Prepare the destination. From here on files exist on disk, so
    // shutdown waits for this handler to clean up.
    let _busy = BusyGuard::new(&inner.busy_receivers);
    let title = manifest.title();
    let t = inner.new_transfer(Direction::Receive, sender.name.clone(), sender.platform, ip.to_string(), title.clone());
    t.set_meta(title, manifest.total_bytes, manifest.file_count);
    let dir = inner.settings.read().download_dir.clone();
    let cancel = t.cancel.clone();
    let prepared = tokio::task::spawn_blocking(move || prepare(&manifest, &dir, &cancel)).await;
    let plan = match prepared {
        Ok(Ok(p)) => p,
        Ok(Err(_)) if t.cancel.is_cancelled() => {
            let reason = format!("Cancelled by {}", inner.device.read().name);
            let _ = protocol::write_msg(&mut sock, &Message::Decline { reason }).await;
            return;
        }
        Ok(Err(e)) => return refuse(&t, &mut sock, e).await,
        Err(e) => return refuse(&t, &mut sock, anyhow!("{e}")).await,
    };
    t.set_location(plan.location);
    t.files_done.store(plan.done_files, Relaxed);

    let streams = max_streams.clamp(1, inner.settings.read().parallel_streams.max(1));
    let token = uuid::Uuid::new_v4().simple().to_string();
    let sess = Arc::new(RecvSession {
        transfer: t.clone(),
        token: token.clone(),
        files: plan.slots,
        folders: plan.folders,
        chunk: chunk_size,
        handles: Mutex::new(HashMap::new()),
        closed: RwLock::new(false),
        done: Mutex::new(HashSet::new()),
        remaining: AtomicU64::new(plan.remaining),
        active: AtomicU32::new(0),
        budget: inner.recv_budget.clone(),
        failure: Mutex::new(None),
        failed: Notify::new(),
    });
    inner.sessions.lock().insert(session.clone(), sess.clone());

    if protocol::write_msg(&mut sock, &Message::Accept { token, streams }).await.is_err() {
        t.set_status(TransferStatus::Failed("The sender disconnected".into()));
    } else {
        t.mark_started();
        t.set_status(TransferStatus::Transferring);
        control_loop(&sess, sock).await;
    }

    // 3. Clean up.
    inner.sessions.lock().remove(&session);
    t.cancel.cancel();
    t.streams.store(0, Relaxed);
    let completed = t.status() == TransferStatus::Completed;
    let s = sess.clone();
    let _ = tokio::task::spawn_blocking(move || {
        *s.closed.write() = true; // waits for in-flight writes
        s.handles.lock().clear();
        if !completed {
            s.remove_parts();
        }
    })
    .await;
}

/// Counts a live receive handler for as long as it is held.
struct BusyGuard<'a>(&'a AtomicUsize);

impl<'a> BusyGuard<'a> {
    fn new(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Relaxed);
        BusyGuard(count)
    }
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

async fn refuse(t: &Transfer, sock: &mut TcpStream, e: anyhow::Error) {
    let msg = format!("Could not prepare the download folder: {e:#}");
    t.set_status(TransferStatus::Failed(msg.clone()));
    let _ = protocol::write_msg(sock, &Message::Decline { reason: msg }).await;
}

async fn control_loop(sess: &Arc<RecvSession>, sock: TcpStream) {
    let t = &sess.transfer;
    let (mut rd, mut wr) = sock.into_split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Message>();
    let writer = tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await {
            if protocol::write_msg(&mut wr, &m).await.is_err() {
                break;
            }
        }
        let _ = wr.shutdown().await;
    });
    t.attach_ctrl(out_tx);

    let mut rounds = 0;
    loop {
        tokio::select! {
            m = protocol::read_msg(&mut rd) => match m {
                Ok(Message::Pause) => { t.set_paused(true); }
                Ok(Message::Resume) => { t.set_paused(false); }
                Ok(Message::Cancel { reason }) => {
                    let reason = if reason.is_empty() { "Cancelled by the sender".into() } else { reason };
                    t.set_status(TransferStatus::Cancelled(reason));
                    break;
                }
                Ok(Message::Failed { reason }) => {
                    t.set_status(TransferStatus::Failed(format!("Sender error: {reason}")));
                    break;
                }
                Ok(Message::SenderDone) => {
                    t.set_status(TransferStatus::Finalizing);
                    sess.wait_idle().await;
                    if let Some(err) = sess.failure.lock().clone() {
                        t.send_ctrl(Message::Failed { reason: err.clone() });
                        t.set_status(TransferStatus::Failed(err));
                        break;
                    }
                    if sess.remaining.load(Relaxed) == 0 {
                        t.send_ctrl(Message::Complete);
                        t.set_status(TransferStatus::Completed);
                        break;
                    }
                    rounds += 1;
                    if rounds > MAX_REPAIR_ROUNDS {
                        let reason = "Too many chunks went missing; giving up".to_string();
                        t.send_ctrl(Message::Failed { reason: reason.clone() });
                        t.set_status(TransferStatus::Failed(reason));
                        break;
                    }
                    let chunks = sess.missing();
                    tracing::info!("transfer {}: requesting {} missing chunks", t.id, chunks.len());
                    t.set_status(TransferStatus::Transferring);
                    t.send_ctrl(Message::Missing { chunks });
                }
                Ok(_) => {}
                Err(_) => {
                    t.set_status(TransferStatus::Failed("Lost connection to the sender".into()));
                    break;
                }
            },
            _ = sess.failed.notified() => {
                let err = sess.failure.lock().clone().unwrap_or_else(|| "Write error".into());
                t.send_ctrl(Message::Failed { reason: err.clone() });
                t.set_status(TransferStatus::Failed(err));
                break;
            }
            _ = t.cancel.cancelled() => break,
        }
    }
    t.detach_ctrl();
    let _ = timeout(Duration::from_secs(3), writer).await;
}

/// Serves one data connection of an accepted session.
pub(crate) async fn handle_data(sess: Arc<RecvSession>, mut sock: TcpStream) {
    sess.active.fetch_add(1, Relaxed);
    sess.transfer.streams.fetch_add(1, Relaxed);
    let cancel = sess.transfer.cancel.clone();
    let res = tokio::select! {
        r = data_loop(&sess, &mut sock) => r,
        _ = cancel.cancelled() => Ok(()),
    };
    if let Err(e) = res {
        tracing::debug!("data stream closed: {e:#}");
    }
    sess.transfer.streams.fetch_sub(1, Relaxed);
    sess.active.fetch_sub(1, Relaxed);
}

async fn data_loop(sess: &Arc<RecvSession>, sock: &mut TcpStream) -> Result<()> {
    let mut pending: JoinSet<Result<()>> = JoinSet::new();
    let res: Result<()> = async {
        let mut hb = [0u8; ChunkHeader::LEN];
        loop {
            sock.read_exact(&mut hb).await?;
            let h = ChunkHeader::decode(&hb);
            if h.is_end() {
                return Ok(());
            }
            sess.validate(&h)?;
            let permit = sess.budget.acquire(h.len as u64).await;
            let mut buf = vec![0u8; h.len as usize];
            sock.read_exact(&mut buf).await?;
            if chunk_hash(&buf) != h.hash {
                bail!("checksum mismatch in chunk {}@{}", h.file, h.offset);
            }
            let s = sess.clone();
            pending.spawn(async move {
                let r = s.store(h, buf).await;
                drop(permit);
                r
            });
            while let Some(r) = pending.try_join_next() {
                r??;
            }
        }
    }
    .await;
    // Let in-flight writes finish before reporting this stream idle.
    while let Some(r) = pending.join_next().await {
        match r {
            Ok(Err(e)) => sess.fail(format!("{e:#}")),
            Err(e) => sess.fail(format!("write task crashed: {e}")),
            Ok(Ok(())) => {}
        }
    }
    res
}

impl RecvSession {
    fn validate(&self, h: &ChunkHeader) -> Result<()> {
        let slot = self
            .files
            .get(h.file as usize)
            .and_then(Option::as_ref)
            .ok_or_else(|| anyhow!("chunk for unknown file {}", h.file))?;
        if h.len == 0 || h.len > MAX_CHUNK || h.offset.checked_add(h.len as u64).is_none_or(|end| end > slot.size) {
            bail!("chunk out of bounds");
        }
        Ok(())
    }

    /// Writes a verified chunk and does the bookkeeping.
    async fn store(self: Arc<Self>, h: ChunkHeader, buf: Vec<u8>) -> Result<()> {
        let slot = self.files[h.file as usize].as_ref().expect("validated");
        if slot.complete.load(Relaxed) || self.done.lock().contains(&(h.file, h.offset)) {
            return Ok(()); // duplicate from a resend
        }
        let this = self.clone();
        let write = tokio::task::spawn_blocking(move || -> Result<()> {
            let closed = this.closed.read();
            if *closed {
                bail!("the transfer has ended");
            }
            let f = this.handle(h.file)?;
            fsio::write_all_at(&f, &buf, h.offset)?;
            Ok(())
        })
        .await
        .context("write task failed")?;
        if let Err(e) = write {
            let msg = format!("Could not write {}: {e:#}", slot.dest.display());
            self.fail(msg.clone());
            bail!(msg);
        }
        if !self.done.lock().insert((h.file, h.offset)) {
            return Ok(());
        }
        self.transfer.add_bytes(h.len as u64);
        self.transfer.set_current(&slot.name);
        let got = slot.received.fetch_add(h.len as u64, Relaxed) + h.len as u64;
        if got >= slot.size {
            self.finish_file(h.file).await?;
        }
        Ok(())
    }

    fn handle(&self, idx: u32) -> Result<Arc<File>> {
        let mut map = self.handles.lock();
        if let Some(f) = map.get(&idx) {
            return Ok(f.clone());
        }
        let slot = self.files[idx as usize].as_ref().expect("validated");
        if let Some(parent) = slot.part.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&slot.part)
            .with_context(|| format!("creating {}", slot.part.display()))?;
        f.set_len(slot.size)?;
        let f = Arc::new(f);
        map.insert(idx, f.clone());
        Ok(f)
    }

    async fn finish_file(&self, idx: u32) -> Result<()> {
        let slot = self.files[idx as usize].as_ref().expect("validated");
        if slot.complete.swap(true, Relaxed) {
            return Ok(());
        }
        let handle = self.handles.lock().remove(&idx);
        let (part, dest) = (slot.part.clone(), slot.dest.clone());
        tokio::task::spawn_blocking(move || -> Result<()> {
            drop(handle);
            let dest = if dest.exists() {
                let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                fsio::unique_path(dest.parent().unwrap_or(Path::new(".")), &name)
            } else {
                dest
            };
            std::fs::rename(&part, &dest).with_context(|| format!("finishing {}", dest.display()))?;
            Ok(())
        })
        .await
        .context("rename task failed")??;
        // The dedupe set is only needed for files still in progress.
        {
            let mut done = self.done.lock();
            let mut off = 0;
            while off < slot.size {
                done.remove(&(idx, off));
                off += self.chunk;
            }
        }
        self.transfer.files_done.fetch_add(1, Relaxed);
        self.remaining.fetch_sub(1, Relaxed);
        Ok(())
    }

    fn fail(&self, msg: String) {
        let mut f = self.failure.lock();
        if f.is_none() {
            *f = Some(msg);
            self.failed.notify_one();
        }
    }

    async fn wait_idle(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.active.load(Relaxed) > 0 && Instant::now() < deadline {
            sleep(Duration::from_millis(20)).await;
        }
    }

    fn missing(&self) -> Vec<ChunkRef> {
        let done = self.done.lock();
        let mut out = Vec::new();
        for (i, slot) in self.files.iter().enumerate() {
            let Some(slot) = slot else { continue };
            if slot.complete.load(Relaxed) {
                continue;
            }
            let mut off = 0;
            while off < slot.size {
                let len = (slot.size - off).min(self.chunk);
                if !done.contains(&(i as u32, off)) {
                    out.push((i as u32, off, len as u32));
                }
                off += len;
            }
        }
        out
    }

    /// After a failed or cancelled transfer: delete partial files and any
    /// folders left empty. Files that completed are kept.
    fn remove_parts(&self) {
        for slot in self.files.iter().flatten() {
            if !slot.complete.load(Relaxed) {
                let _ = std::fs::remove_file(&slot.part);
            } else if slot.size == 0 {
                // Created up front by `prepare`, not real progress.
                let _ = std::fs::remove_file(&slot.dest);
            }
        }
        for root in &self.folders {
            prune_empty_dirs(root);
        }
    }
}

struct Plan {
    slots: Vec<Option<FileSlot>>,
    remaining: u64,
    done_files: u64,
    location: PathBuf,
    folders: Vec<PathBuf>,
}

/// Maps every manifest entry to a safe, non-conflicting local path and creates
/// folders and empty files. On error or cancellation, everything it created is
/// removed again.
fn prepare(manifest: &Manifest, dir: &Path, cancel: &CancellationToken) -> Result<Plan> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut roots: HashMap<String, PathBuf> = HashMap::new();
    let mut empties: Vec<PathBuf> = Vec::new();
    let result = prepare_entries(manifest, dir, cancel, &mut roots, &mut empties);
    if result.is_err() {
        for f in &empties {
            let _ = std::fs::remove_file(f);
        }
        for root in roots.values().filter(|r| r.is_dir()) {
            prune_empty_dirs(root);
        }
    }
    result
}

/// Removes `root` and every folder below it that is empty.
fn prune_empty_dirs(root: &Path) {
    for e in walkdir::WalkDir::new(root).contents_first(true).into_iter().flatten() {
        if e.file_type().is_dir() {
            let _ = std::fs::remove_dir(e.path()); // only succeeds when empty
        }
    }
}

fn prepare_entries(
    manifest: &Manifest,
    dir: &Path,
    cancel: &CancellationToken,
    roots: &mut HashMap<String, PathBuf>,
    empties: &mut Vec<PathBuf>,
) -> Result<Plan> {
    // Folders already created, so each one costs a single syscall.
    let mut made: HashSet<PathBuf> = HashSet::new();
    let mut ensure_dir = |d: &Path| -> Result<()> {
        if !made.contains(d) {
            std::fs::create_dir_all(d).with_context(|| format!("creating {}", d.display()))?;
            made.insert(d.to_path_buf());
        }
        Ok(())
    };
    let mut slots = Vec::with_capacity(manifest.entries.len());
    let (mut remaining, mut done_files) = (0, 0);

    for e in &manifest.entries {
        if cancel.is_cancelled() {
            bail!("cancelled");
        }
        let rel = manifest::sanitize_rel_path(&e.path)
            .ok_or_else(|| anyhow!("refusing unsafe path from sender: {}", e.path))?;
        let mut comps = rel.components();
        let first = comps.next().expect("non-empty").as_os_str().to_string_lossy().into_owned();
        let rest: PathBuf = comps.collect();
        let root = roots.entry(first.to_lowercase()).or_insert_with(|| fsio::unique_path(dir, &first)).clone();
        let dest = if rest.as_os_str().is_empty() { root } else { root.join(rest) };

        if e.dir {
            ensure_dir(&dest)?;
            slots.push(None);
            continue;
        }
        if let Some(parent) = dest.parent() {
            ensure_dir(parent)?;
        }
        let part = fsio::part_path(&dest);
        let complete = e.size == 0;
        if complete {
            File::create(&dest).with_context(|| format!("creating {}", dest.display()))?;
            empties.push(dest.clone());
            done_files += 1;
        } else {
            remaining += 1;
        }
        slots.push(Some(FileSlot {
            dest,
            part,
            size: e.size,
            name: e.path.clone(),
            received: AtomicU64::new(0),
            complete: AtomicBool::new(complete),
        }));
    }

    let folders: Vec<PathBuf> = roots.values().filter(|r| r.is_dir()).cloned().collect();
    let location = match folders.as_slice() {
        [only] if manifest.roots.len() == 1 => only.clone(),
        _ => dir.to_path_buf(),
    };
    Ok(Plan { slots, remaining, done_files, location, folders })
}
