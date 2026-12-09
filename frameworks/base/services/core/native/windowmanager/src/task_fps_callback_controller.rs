// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Reached `TaskFpsCallbackController` constructor; native FPS callback registration is later.

use binder::DeathRecipient;
use native_framework::native_context_impl::NativeApplicationContext;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// One WMS-owned TaskFpsCallbackController, preserving its distinct callback and death maps.
#[allow(dead_code)]
pub(in crate::window_manager) struct TaskFpsCallbackController {
    context: NativeApplicationContext,
    task_fps_callbacks: Mutex<HashMap<usize, u64>>,
    death_recipients: Mutex<HashMap<usize, DeathRecipient>>,
}

impl TaskFpsCallbackController {
    /// The Java constructor retains the same Context and creates two empty HashMaps; no native
    /// FPS listener or death recipient is registered until a later Binder method is invoked.
    pub(in crate::window_manager) fn new(context: NativeApplicationContext) -> Arc<Self> {
        Arc::new(Self {
            context,
            task_fps_callbacks: Mutex::new(HashMap::new()),
            death_recipients: Mutex::new(HashMap::new()),
        })
    }
}
