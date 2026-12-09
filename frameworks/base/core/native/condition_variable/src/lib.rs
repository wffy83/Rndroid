// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/ConditionVariable.java
//   Copyright (C) 2006 The Android Open Source Project

//! Native sticky condition corresponding to android.os.ConditionVariable.java.
//! condition / owned value / this instance's predicate / final borrowed call ends.
//! changed / owned Condvar / publication of that same predicate / final borrowed call ends.
//! Waits release the predicate mutex atomically; no Java monitor, Thread attachment,
//! shared wait set, callback, or additional execution thread is involved.
//! Deadlines retain elapsedRealtime and Java long wrapping arithmetic. Java's
//! swallowed InterruptedException/Thread interrupt-bit protocol is retired;
//! this uninterruptible condition carries no task-cancellation state.

use std::sync::{Condvar, Mutex};
use std::time::Duration;
mod sdk;

/// A sticky open/closed condition with its own native predicate and waiters.
pub struct ConditionVariable {
    condition: Mutex<bool>,
    changed: Condvar,
}

impl ConditionVariable {
    /// Constructs a closed condition without starting a thread.
    pub fn new() -> Self {
        Self::with_state(false)
    }

    /// Constructs the given sticky state without publishing a notification.
    pub fn with_state(state: bool) -> Self {
        Self {
            condition: Mutex::new(state),
            changed: Condvar::new(),
        }
    }

    /// Opens the condition, notifying all waiters only on a closed-to-open transition.
    pub fn open(&self) {
        let mut condition = self
            .condition
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !*condition {
            *condition = true;
            self.changed.notify_all();
        }
    }

    /// Closes the same predicate; subsequent blocks wait for a later open.
    pub fn close(&self) {
        *self
            .condition
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = false;
    }

    /// Waits until open, rechecking after every notification or spurious wake.
    pub fn block(&self) {
        let mut condition = self
            .condition
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        while !*condition {
            condition = self
                .changed
                .wait(condition)
                .unwrap_or_else(|error| error.into_inner());
        }
    }

    /// Zero waits indefinitely; negative or wrapped deadlines return the current state.
    /// Each timed wake rereads the original Android elapsed-realtime clock.
    pub fn block_timeout(&self, timeout_ms: i64) -> bool {
        if timeout_ms == 0 {
            self.block();
            return true;
        }
        let mut condition = self
            .condition
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut now = native_handler_runtime::elapsed_realtime_millis() as i64;
        let end = now.wrapping_add(timeout_ms);
        while !*condition && now < end {
            let remaining = end.wrapping_sub(now) as u64;
            (condition, _) = self
                .changed
                .wait_timeout(condition, Duration::from_millis(remaining))
                .unwrap_or_else(|error| error.into_inner());
            now = native_handler_runtime::elapsed_realtime_millis() as i64;
        }
        *condition
    }
}

impl Default for ConditionVariable {
    fn default() -> Self {
        Self::new()
    }
}
