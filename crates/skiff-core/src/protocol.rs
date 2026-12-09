// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Wire protocol.
//!
//! Control messages are length-prefixed JSON frames (`u32` big-endian length + body).
//! File data travels on separate data connections as binary chunks: a fixed
//! 24-byte [`ChunkHeader`] followed by `len` raw bytes.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::manifest::Manifest;

pub const MAGIC: &str = "SKIFF";
pub const PROTOCOL_VERSION: u32 = 1;
pub const DISCOVERY_PORT: u16 = 47800;
pub const DEFAULT_TRANSFER_PORT: u16 = 47801;
/// Largest control frame accepted (a manifest for a huge folder can be big).
const MAX_FRAME: usize = 256 * 1024 * 1024;
/// Largest data chunk accepted from a peer.
pub const MAX_CHUNK: u32 = 64 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Windows,
    Linux,
    Macos,
    Android,
    Other,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "android") {
            Self::Android
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else if cfg!(target_os = "macos") {
            Self::Macos
        } else {
            Self::Other
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Linux => "Linux",
            Self::Macos => "macOS",
            Self::Android => "Android",
            Self::Other => "Device",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    /// TCP port the device accepts transfers on.
    pub port: u16,
    pub version: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BeaconKind {
    /// Periodic "I'm here".
    Announce,
    /// "Who is out there?" Everyone answers with a unicast `Reply`.
    Probe,
    Reply,
    /// Going offline.
    Bye,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Beacon {
    pub magic: String,
    pub proto: u32,
    pub kind: BeaconKind,
    pub device: DeviceInfo,
}

impl Beacon {
    pub fn new(kind: BeaconKind, device: DeviceInfo) -> Self {
        Self { magic: MAGIC.into(), proto: PROTOCOL_VERSION, kind, device }
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let b: Beacon = serde_json::from_slice(bytes).ok()?;
        (b.magic == MAGIC && b.proto == PROTOCOL_VERSION).then_some(b)
    }
}

/// A chunk reference: (entry index, byte offset, length).
pub type ChunkRef = (u32, u64, u32);

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    /// Sender -> receiver, first frame of a control connection.
    Offer {
        proto: u32,
        session: String,
        sender: DeviceInfo,
        manifest: Manifest,
        max_streams: u32,
        chunk_size: u64,
    },
    Accept {
        token: String,
        streams: u32,
    },
    Decline {
        reason: String,
    },
    /// First frame of a data connection.
    DataHello {
        session: String,
        token: String,
    },
    Pause,
    Resume,
    /// Sender has pushed every chunk it had queued.
    SenderDone,
    /// Receiver is still missing these chunks; sender resends them.
    Missing {
        chunks: Vec<ChunkRef>,
    },
    /// Receiver verified and stored everything.
    Complete,
    Failed {
        reason: String,
    },
    Cancel {
        reason: String,
    },
}

impl Message {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Offer { .. } => "offer",
            Self::Accept { .. } => "accept",
            Self::Decline { .. } => "decline",
            Self::DataHello { .. } => "data_hello",
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::SenderDone => "sender_done",
            Self::Missing { .. } => "missing",
            Self::Complete => "complete",
            Self::Failed { .. } => "failed",
            Self::Cancel { .. } => "cancel",
        }
    }
}

pub async fn write_msg<W: AsyncWrite + Unpin>(w: &mut W, msg: &Message) -> Result<()> {
    let body = serde_json::to_vec(msg)?;
    if body.len() > MAX_FRAME {
        bail!("message too large ({} bytes)", body.len());
    }
    let mut frame = Vec::with_capacity(body.len() + 4);
    frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
    frame.extend_from_slice(&body);
    w.write_all(&frame).await?;
    w.flush().await?;
    Ok(())
}

pub async fn read_msg<R: AsyncRead + Unpin>(r: &mut R) -> Result<Message> {
    let len = r.read_u32().await? as usize;
    if len > MAX_FRAME {
        bail!("peer sent an oversized frame ({len} bytes)");
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await?;
    Ok(serde_json::from_slice(&body)?)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkHeader {
    pub file: u32,
    pub len: u32,
    pub offset: u64,
    /// xxh3-64 of the chunk payload.
    pub hash: u64,
}

impl ChunkHeader {
    pub const LEN: usize = 24;
    const END: u32 = u32::MAX;

    /// Marks the clean end of a data connection.
    pub fn end() -> Self {
        Self { file: Self::END, len: 0, offset: 0, hash: 0 }
    }

    pub fn is_end(&self) -> bool {
        self.file == Self::END
    }

    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut b = [0u8; Self::LEN];
        b[0..4].copy_from_slice(&self.file.to_le_bytes());
        b[4..8].copy_from_slice(&self.len.to_le_bytes());
        b[8..16].copy_from_slice(&self.offset.to_le_bytes());
        b[16..24].copy_from_slice(&self.hash.to_le_bytes());
        b
    }

    pub fn decode(b: &[u8; Self::LEN]) -> Self {
        let u32_at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        let u64_at = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
        Self { file: u32_at(0), len: u32_at(4), offset: u64_at(8), hash: u64_at(16) }
    }
}

pub fn chunk_hash(data: &[u8]) -> u64 {
    xxhash_rust::xxh3::xxh3_64(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip() {
        let h = ChunkHeader { file: 7, len: 4096, offset: 1 << 40, hash: 0xdead_beef };
        assert_eq!(ChunkHeader::decode(&h.encode()), h);
        assert!(ChunkHeader::decode(&ChunkHeader::end().encode()).is_end());
    }

    #[test]
    fn beacon_roundtrip() {
        let d = DeviceInfo {
            id: "abc".into(),
            name: "Box".into(),
            platform: Platform::Linux,
            port: 1,
            version: "1".into(),
        };
        let b = Beacon::new(BeaconKind::Probe, d.clone());
        let back = Beacon::decode(&b.encode()).unwrap();
        assert_eq!(back.device, d);
        assert!(Beacon::decode(b"{\"magic\":\"nope\"}").is_none());
    }
}
