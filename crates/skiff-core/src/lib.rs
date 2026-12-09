// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Skiff core.
//!
//! * [`discovery`] finds other Skiff devices on the LAN with UDP broadcast beacons.
//! * [`engine::Engine`] owns the async runtime, the TCP listener and every transfer.
//! * Transfers split files into chunks that are streamed over several parallel TCP
//!   connections, with a global memory budget bounding the bytes held in flight.

pub mod budget;
pub mod config;
pub mod discovery;
pub mod engine;
pub mod fmt;
pub mod fsio;
pub mod manifest;
pub mod protocol;
mod signal;
pub mod transfer;

pub use config::{Settings, TrustedDevice};
pub use discovery::Peer;
pub use engine::{Engine, EngineWatch, IncomingRequest};
pub use manifest::Root;
pub use protocol::{DeviceInfo, Platform};
pub use transfer::{Direction, Transfer, TransferStatus};

pub const APP_NAME: &str = "Skiff";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Where the source code lives. Shown in the app's About section.
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// Author attribution that must be preserved in copies (see NOTICE).
pub const COPYRIGHT: &str = "Copyright (C) 2026 devgalib and Skiff contributors";
