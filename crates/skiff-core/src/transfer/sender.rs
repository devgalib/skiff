// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Sending side.
//!
//! Pipeline per transfer:
//!
//! ```text
//!  work queue ──► reader tasks (disk, budgeted) ──► bounded channel ──► N stream workers (TCP)
//! ```
//!
//! Readers pull chunk descriptors and read them with positioned IO, so a single
//! huge file is spread over every stream. A stream that breaks reconnects and
//! retries its chunk. When everything is sent the receiver reports which chunks
//! it is still missing (if any) and those are resent, so a dropped connection
//! never corrupts or silently truncates a file.

use std::collections::VecDeque;
use std::fs::File;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use bytes::Buf;
use parking_lot::Mutex;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Mutex as AsyncMutex};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

use super::{Transfer, TransferStatus};
use crate::budget::{BudgetPermit, MemoryBudget};
use crate::fsio;
use crate::manifest;
use crate::protocol::{self, chunk_hash, ChunkHeader, ChunkRef, DeviceInfo, Message, MAX_CHUNK};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const ACCEPT_TIMEOUT: Duration = Duration::from_secs(300);
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_REPAIR_ROUNDS: u32 = 4;
const MAX_STREAM_RETRIES: u32 = 4;

pub(crate) struct SendJob {
    pub transfer: Arc<Transfer>,
    pub target: SocketAddr,
    pub paths: Vec<PathBuf>,
    pub me: DeviceInfo,
    pub streams: u32,
    pub chunk_size: u64,
    pub budget: MemoryBudget,
}

pub(crate) async fn run(job: SendJob) {
    let t = job.transfer.clone();
    let result = tokio::select! {
        r = run_inner(job) => r,
        _ = t.cancel.cancelled() => Ok(()),
    };
    match result {
        Ok(()) => {
            t.set_status(TransferStatus::Completed);
        }
        Err(e) => {
            tracing::warn!("send {} failed: {e:#}", t.id);
            t.set_status(TransferStatus::Failed(format!("{e:#}")));
        }
    }
    t.detach_ctrl();
    t.cancel.cancel();
    t.streams.store(0, Relaxed);
}

async fn run_inner(job: SendJob) -> Result<()> {
    let t = job.transfer.clone();
    t.set_status(TransferStatus::Preparing);
    let paths = job.paths.clone();
    let set = tokio::task::spawn_blocking(move || manifest::build(&paths)).await.context("scanning files failed")??;
    let total = set.manifest.total_bytes;
    let file_count = set.manifest.file_count;
    t.set_meta(set.manifest.title(), total, file_count);

    t.set_status(TransferStatus::Connecting);
    let mut ctrl = connect(job.target).await?;
    let session = uuid::Uuid::new_v4().simple().to_string();
    let offer = Message::Offer {
        proto: protocol::PROTOCOL_VERSION,
        session: session.clone(),
        sender: job.me.clone(),
        manifest: set.manifest.clone(),
        max_streams: job.streams,
        chunk_size: job.chunk_size,
    };
    protocol::write_msg(&mut ctrl, &offer).await.context("Failed to send the request")?;

    t.set_status(TransferStatus::WaitingForAccept);
    let reply = timeout(ACCEPT_TIMEOUT, protocol::read_msg(&mut ctrl))
        .await
        .map_err(|_| anyhow!("The other device did not answer in time"))?
        .context("The other device closed the connection")?;
    let (token, streams) = match reply {
        Message::Accept { token, streams } => (token, streams.clamp(1, job.streams.max(1))),
        Message::Decline { reason } => {
            t.set_status(TransferStatus::Declined(reason));
            return Ok(());
        }
        other => bail!("Unexpected reply from the other device ({})", other.kind()),
    };

    // Control channel: a reader task feeding `inbox` and a writer task draining `out`.
    let (mut rd, mut wr) = ctrl.into_split();
    let (in_tx, mut inbox) = mpsc::unbounded_channel::<Option<Message>>();
    tokio::spawn(async move {
        loop {
            match protocol::read_msg(&mut rd).await {
                Ok(m) => {
                    if in_tx.send(Some(m)).is_err() {
                        break;
                    }
                }
                Err(_) => {
                    let _ = in_tx.send(None);
                    break;
                }
            }
        }
    });
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Message>();
    tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await {
            if protocol::write_msg(&mut wr, &m).await.is_err() {
                break;
            }
        }
        let _ = wr.shutdown().await;
    });
    t.attach_ctrl(out_tx);

    let sizes: Vec<u64> = set.manifest.entries.iter().map(|e| if e.dir { 0 } else { e.size }).collect();
    let names: Vec<String> = set.manifest.entries.iter().map(|e| e.path.clone()).collect();
    // Empty files need no data; count them as done up front.
    let empty_files = set.manifest.entries.iter().filter(|e| !e.dir && e.size == 0).count() as u64;
    t.files_done.store(empty_files, Relaxed);

    let ctx = Arc::new(PumpCtx {
        transfer: t.clone(),
        target: job.target,
        session,
        token,
        streams,
        sources: set.sources,
        sizes,
        names,
        budget: job.budget.clone(),
    });

    t.mark_started();
    t.set_status(TransferStatus::Transferring);
    let mut queue = WorkQueue::sequential(ctx.sizes.clone(), job.chunk_size);
    let mut rounds = 0;
    loop {
        let worker_err = pump(&ctx, queue, &mut inbox).await?;
        if t.status().is_finished() {
            return Ok(());
        }
        t.set_status(TransferStatus::Finalizing);
        t.send_ctrl(Message::SenderDone);
        match wait_final(&t, &mut inbox).await? {
            Final::Complete => {
                t.set_bytes(total);
                t.files_done.store(file_count, Relaxed);
                return Ok(());
            }
            Final::Stopped => return Ok(()),
            Final::Missing(chunks) => {
                rounds += 1;
                if rounds > MAX_REPAIR_ROUNDS {
                    return Err(match worker_err {
                        Some(e) => e.context("Too many network errors"),
                        None => anyhow!("Too many network errors, giving up"),
                    });
                }
                for &(file, offset, len) in &chunks {
                    let size =
                        *ctx.sizes.get(file as usize).ok_or_else(|| anyhow!("Receiver asked for an unknown file"))?;
                    if len == 0 || len > MAX_CHUNK || offset + len as u64 > size {
                        bail!("Receiver asked for an invalid chunk");
                    }
                }
                let missing: u64 = chunks.iter().map(|c| c.2 as u64).sum();
                tracing::info!("transfer {}: resending {} chunks ({missing} bytes)", t.id, chunks.len());
                t.set_bytes(total.saturating_sub(missing));
                t.set_status(TransferStatus::Transferring);
                queue = WorkQueue::list(chunks);
                if worker_err.is_some() {
                    sleep(Duration::from_millis(400 * rounds as u64)).await;
                }
            }
        }
    }
}

enum Final {
    Complete,
    Missing(Vec<ChunkRef>),
    Stopped,
}

async fn wait_final(t: &Transfer, inbox: &mut mpsc::UnboundedReceiver<Option<Message>>) -> Result<Final> {
    loop {
        let m = timeout(CONFIRM_TIMEOUT, inbox.recv())
            .await
            .map_err(|_| anyhow!("The other device did not confirm the transfer"))?;
        match m {
            Some(Some(Message::Complete)) => return Ok(Final::Complete),
            Some(Some(Message::Missing { chunks })) => return Ok(Final::Missing(chunks)),
            Some(Some(m)) => {
                if handle_remote(t, m)? {
                    return Ok(Final::Stopped);
                }
            }
            _ => bail!("Lost connection to the other device"),
        }
    }
}

/// Applies a control message from the receiver. `Ok(true)` = transfer stopped.
fn handle_remote(t: &Transfer, m: Message) -> Result<bool> {
    match m {
        Message::Pause => {
            t.set_paused(true);
        }
        Message::Resume => {
            t.set_paused(false);
        }
        Message::Cancel { reason } => {
            let reason = if reason.is_empty() { "Cancelled by the other device".into() } else { reason };
            t.set_status(TransferStatus::Cancelled(reason));
            return Ok(true);
        }
        Message::Failed { reason } => bail!("The other device reported an error: {reason}"),
        _ => {}
    }
    Ok(false)
}

struct PumpCtx {
    transfer: Arc<Transfer>,
    target: SocketAddr,
    session: String,
    token: String,
    streams: u32,
    sources: Vec<PathBuf>,
    sizes: Vec<u64>,
    names: Vec<String>,
    budget: MemoryBudget,
}

/// A chunk read from disk, holding its share of the memory budget.
struct Loaded {
    header: ChunkHeader,
    data: Vec<u8>,
    _permit: BudgetPermit,
}

/// Hands out chunks: first an explicit list (repairs), then a sequential walk.
struct WorkQueue {
    list: Mutex<VecDeque<ChunkRef>>,
    seq: Mutex<(usize, u64)>,
    sizes: Vec<u64>,
    chunk: u64,
}

impl WorkQueue {
    fn sequential(sizes: Vec<u64>, chunk: u64) -> Self {
        Self { list: Mutex::new(VecDeque::new()), seq: Mutex::new((0, 0)), sizes, chunk: chunk.max(1) }
    }

    fn list(chunks: Vec<ChunkRef>) -> Self {
        Self { list: Mutex::new(chunks.into()), seq: Mutex::new((0, 0)), sizes: Vec::new(), chunk: 1 }
    }

    fn next(&self) -> Option<ChunkRef> {
        if let Some(c) = self.list.lock().pop_front() {
            return Some(c);
        }
        let mut s = self.seq.lock();
        loop {
            let (i, off) = *s;
            let size = *self.sizes.get(i)?;
            if off >= size {
                *s = (i + 1, 0);
                continue;
            }
            let len = (size - off).min(self.chunk);
            *s = (i, off + len);
            return Some((i as u32, off, len as u32));
        }
    }
}

/// Runs one round of readers + stream workers until the queue is drained.
/// Returns the last stream error, if any stream gave up (the repair round
/// will resend whatever it lost).
async fn pump(
    ctx: &Arc<PumpCtx>,
    queue: WorkQueue,
    inbox: &mut mpsc::UnboundedReceiver<Option<Message>>,
) -> Result<Option<anyhow::Error>> {
    let t = &ctx.transfer;
    let queue = Arc::new(queue);
    let (tx, rx) = mpsc::channel::<Loaded>(ctx.streams as usize * 2);
    let rx = Arc::new(AsyncMutex::new(rx));

    let mut readers = JoinSet::new();
    for _ in 0..ctx.streams.clamp(1, 8) {
        readers.spawn(reader(ctx.clone(), queue.clone(), tx.clone()));
    }
    drop(tx);
    let mut workers = JoinSet::new();
    for _ in 0..ctx.streams {
        workers.spawn(stream_worker(ctx.clone(), rx.clone()));
    }
    drop(rx);

    let mut last_err = None;
    let (mut readers_done, mut workers_done) = (false, false);
    while !(readers_done && workers_done) {
        tokio::select! {
            r = readers.join_next(), if !readers_done => match r {
                None => readers_done = true,
                Some(Ok(Ok(()))) => {}
                Some(Ok(Err(e))) => return Err(e),
                Some(Err(e)) => return Err(anyhow!("reader task crashed: {e}")),
            },
            r = workers.join_next(), if !workers_done => match r {
                None => workers_done = true,
                Some(Ok(Ok(()))) => {}
                Some(Ok(Err(e))) => {
                    tracing::warn!("transfer {}: stream gave up: {e:#}", t.id);
                    last_err = Some(e);
                }
                Some(Err(e)) => last_err = Some(anyhow!("stream task crashed: {e}")),
            },
            m = inbox.recv() => match m {
                Some(Some(m)) => if handle_remote(t, m)? { return Ok(None) },
                _ => bail!("Lost connection to the other device"),
            },
        }
    }
    Ok(last_err)
}

async fn reader(ctx: Arc<PumpCtx>, queue: Arc<WorkQueue>, tx: mpsc::Sender<Loaded>) -> Result<()> {
    let cancel = ctx.transfer.cancel.clone();
    let mut cached: Option<(u32, Arc<File>)> = None;
    while let Some((file, offset, len)) = queue.next() {
        let permit = tokio::select! {
            p = ctx.budget.acquire(len as u64) => p,
            _ = cancel.cancelled() => break,
        };
        let handle = match &cached {
            Some((i, f)) if *i == file => Some(f.clone()),
            _ => None,
        };
        let path = ctx.sources[file as usize].clone();
        let read = tokio::task::spawn_blocking(move || -> std::io::Result<(Arc<File>, Vec<u8>, u64)> {
            let f = match handle {
                Some(f) => f,
                None => Arc::new(File::open(&path)?),
            };
            let mut buf = vec![0u8; len as usize];
            fsio::read_exact_at(&f, &mut buf, offset)?;
            let hash = chunk_hash(&buf);
            Ok((f, buf, hash))
        })
        .await
        .context("reader task failed")?;
        let (f, data, hash) =
            read.with_context(|| format!("Could not read {}", ctx.sources[file as usize].display()))?;
        cached = Some((file, f));
        let item = Loaded { header: ChunkHeader { file, len, offset, hash }, data, _permit: permit };
        if tx.send(item).await.is_err() {
            break;
        }
    }
    Ok(())
}

async fn stream_worker(ctx: Arc<PumpCtx>, rx: Arc<AsyncMutex<mpsc::Receiver<Loaded>>>) -> Result<()> {
    let t = &ctx.transfer;
    let mut conn: Option<TcpStream> = None;
    let mut last_file = u32::MAX;
    let result: Result<()> = async {
        loop {
            if !t.wait_unpaused().await {
                return Ok(());
            }
            let item = { rx.lock().await.recv().await };
            let Some(item) = item else { return Ok(()) };
            let mut attempts = 0;
            loop {
                if conn.is_none() {
                    match open_stream(&ctx).await {
                        Ok(c) => {
                            conn = Some(c);
                            t.streams.fetch_add(1, Relaxed);
                        }
                        Err(e) => {
                            attempts += 1;
                            if attempts > MAX_STREAM_RETRIES {
                                return Err(e);
                            }
                            sleep(backoff(attempts)).await;
                            continue;
                        }
                    }
                }
                let c = conn.as_mut().expect("connected above");
                match write_chunk(c, &item).await {
                    Ok(()) => break,
                    Err(e) => {
                        conn = None;
                        t.streams.fetch_sub(1, Relaxed);
                        attempts += 1;
                        if attempts > MAX_STREAM_RETRIES {
                            return Err(anyhow::Error::new(e).context("Data stream failed"));
                        }
                        sleep(backoff(attempts)).await;
                    }
                }
            }
            let h = item.header;
            drop(item); // release the memory budget as soon as the bytes are on the wire
            t.add_bytes(h.len as u64);
            if h.offset + h.len as u64 == ctx.sizes[h.file as usize] {
                t.files_done.fetch_add(1, Relaxed);
            }
            if h.file != last_file {
                last_file = h.file;
                t.set_current(&ctx.names[h.file as usize]);
            }
        }
    }
    .await;
    if let Some(mut c) = conn.take() {
        let _ = c.write_all(&ChunkHeader::end().encode()).await;
        let _ = c.shutdown().await;
        t.streams.fetch_sub(1, Relaxed);
    }
    result
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(250 * (1 << attempt.min(4)))
}

async fn connect(addr: SocketAddr) -> Result<TcpStream> {
    let s = timeout(CONNECT_TIMEOUT, TcpStream::connect(addr))
        .await
        .map_err(|_| anyhow!("Timed out connecting to {addr}"))?
        .with_context(|| format!("Could not connect to {addr}"))?;
    s.set_nodelay(true)?;
    Ok(s)
}

async fn open_stream(ctx: &PumpCtx) -> Result<TcpStream> {
    let mut s = connect(ctx.target).await?;
    let hello = Message::DataHello { session: ctx.session.clone(), token: ctx.token.clone() };
    protocol::write_msg(&mut s, &hello).await?;
    Ok(s)
}

async fn write_chunk(c: &mut TcpStream, item: &Loaded) -> std::io::Result<()> {
    let header = item.header.encode();
    let mut buf = (&header[..]).chain(&item.data[..]);
    c.write_all_buf(&mut buf).await
}
