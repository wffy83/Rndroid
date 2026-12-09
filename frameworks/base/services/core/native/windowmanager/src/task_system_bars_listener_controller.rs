// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! TaskSystemBarsListenerController's constructor state. The one process BackgroundThread
//! supplies its original executor; this controller creates no extra thread or queue.

use native_framework::native_background_thread::BackgroundThread;
use native_framework::native_handler_runtime::HandlerExecutor;
use std::collections::HashSet;
use std::io;
use std::sync::{Arc, Mutex};

#[derive(Eq, Hash, PartialEq)]
#[allow(dead_code)]
struct ListenerIdentity(u64);

/// The WMS-owned task-system-bars listener set and shared background executor.
#[allow(dead_code)]
pub(in crate::window_manager) struct TaskSystemBarsListenerController {
    listeners: Mutex<HashSet<ListenerIdentity>>,
    background_executor: HandlerExecutor,
}

impl TaskSystemBarsListenerController {
    /// Initializes the empty HashSet, then obtains BackgroundThread.getExecutor in body order.
    pub(in crate::window_manager) fn new() -> io::Result<Arc<Self>> {
        let listeners = Mutex::new(HashSet::new());
        let background_executor = BackgroundThread::process_shared()?.executor();
        Ok(Arc::new(Self {
            listeners,
            background_executor,
        }))
    }
}
