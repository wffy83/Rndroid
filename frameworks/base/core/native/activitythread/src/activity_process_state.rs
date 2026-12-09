// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityThread.mLastProcessState, protected by the original mAppThread monitor.
use native_monitor_client::Monitor;
use std::sync::atomic::{AtomicI32, Ordering};

pub(super) struct ActivityProcessState {
    // Binder.setProcessState and LaunchActivityItem.preExecute share this same value.
    // NativeActivityThread's diagnostic getter reads it, rather than a second snapshot.
    value: AtomicI32,
    application_thread_monitor: Monitor,
}

impl ActivityProcessState {
    pub(super) fn new() -> Self {
        // Original PROCESS_STATE_UNKNOWN, not PROCESS_STATE_CACHED_EMPTY.
        Self { value: AtomicI32::new(-1), application_thread_monitor: Monitor::new() }
    }

    pub(super) fn get(&self) -> i32 { self.value.load(Ordering::Acquire) }

    pub(super) fn update(&self, state: i32, _from_ipc: bool) {
        let _monitor = self.application_thread_monitor.enter();
        if self.value.load(Ordering::Acquire) == state { return; }
        // updateVmProcessState changes only ART's transitional-GC hint. Its Java/VM
        // mechanism is removed, not replaced with an extra Handler or Android callback.
        // localLOGV is the original false constant, so fromIpc has no logging effect.
        self.value.store(state, Ordering::Release);
    }
}
