// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow injection of an already-existing AOSP Handler/Looper queue.

#![allow(missing_docs)]

pub trait CredentialScheduler: Send + Sync {
    /// Enqueues an asynchronous message on system_server's existing process-main Looper. The
    /// callback must never run inline and `cancel()` must remove that exact queued message, which
    /// lets Credential reproduce ServiceNameBaseResolver's one shared temporary-service Handler
    /// without creating a thread or executor.
    fn schedule(
        &self,
        delay_millis: u64,
        callback: Box<dyn FnOnce() + Send>,
    ) -> Result<u64, String>;
    fn cancel(&self, token: u64);
}
