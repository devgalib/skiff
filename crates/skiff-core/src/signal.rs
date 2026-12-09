// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

use std::sync::Arc;

use parking_lot::RwLock;

type Callback = Arc<dyn Fn() + Send + Sync>;

/// A cheap "something changed" notifier. The GUI hooks a repaint request into it.
#[derive(Clone, Default)]
pub(crate) struct Signal(Arc<RwLock<Option<Callback>>>);

impl Signal {
    pub fn set(&self, f: Callback) {
        *self.0.write() = Some(f);
    }

    pub fn fire(&self) {
        let cb = self.0.read().clone();
        if let Some(cb) = cb {
            cb();
        }
    }
}
