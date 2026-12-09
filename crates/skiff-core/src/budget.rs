// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Global memory budget for in-flight chunk buffers.
//!
//! Every chunk that is read from disk (sender) or from the network (receiver)
//! holds a permit for its size until it has been written out. That puts a hard
//! cap on transfer buffer memory no matter how many transfers or streams run.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tokio::runtime::Handle;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Permits are counted in 64 KiB units.
const UNIT: u64 = 64 * 1024;

#[derive(Clone)]
pub struct MemoryBudget {
    sem: Arc<Semaphore>,
    total_units: Arc<AtomicU64>,
}

/// Releases its share of the budget when dropped.
pub struct BudgetPermit {
    _permit: OwnedSemaphorePermit,
}

fn units(bytes: u64) -> u64 {
    bytes.div_ceil(UNIT).max(1)
}

impl MemoryBudget {
    pub fn new(bytes: u64) -> Self {
        let u = units(bytes);
        Self { sem: Arc::new(Semaphore::new(u as usize)), total_units: Arc::new(AtomicU64::new(u)) }
    }

    pub fn total_bytes(&self) -> u64 {
        self.total_units.load(Ordering::Relaxed) * UNIT
    }

    pub fn in_use_bytes(&self) -> u64 {
        let total = self.total_units.load(Ordering::Relaxed);
        total.saturating_sub(self.sem.available_permits() as u64) * UNIT
    }

    /// Waits until `bytes` of budget are free. A request larger than the whole
    /// budget is clamped so it can never deadlock.
    pub async fn acquire(&self, bytes: u64) -> BudgetPermit {
        let want = units(bytes).min(self.total_units.load(Ordering::Relaxed)).max(1);
        let permit = self
            .sem
            .clone()
            .acquire_many_owned(want.min(u32::MAX as u64) as u32)
            .await
            .expect("memory budget semaphore is never closed");
        BudgetPermit { _permit: permit }
    }

    /// Grows or shrinks the budget at runtime. Shrinking takes effect as buffers drain.
    pub fn resize(&self, bytes: u64, rt: &Handle) {
        let new = units(bytes);
        let old = self.total_units.swap(new, Ordering::Relaxed);
        if new > old {
            self.sem.add_permits((new - old) as usize);
        } else if old > new {
            let diff = (old - new) as usize;
            let forgotten = self.sem.forget_permits(diff);
            let rest = diff - forgotten;
            if rest > 0 {
                let sem = self.sem.clone();
                rt.spawn(async move {
                    if let Ok(p) = sem.acquire_many_owned(rest as u32).await {
                        p.forget();
                    }
                });
            }
        }
    }
}
