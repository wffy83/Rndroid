// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UserController.UserProgressListener: the original local Stub and volatile unlock start time.

use native_framework::native_handler_runtime::{uptime_millis, CallbackFailure};
use native_framework::native_progress_reporter::{ProgressCallbacks, ProgressExtras, ProgressListener, ProgressReporter};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

struct UserProgressListener { unlock_started: AtomicU64 }

impl ProgressCallbacks for UserProgressListener {
    fn on_started(&self, id: i32) -> binder::Result<()> {
        native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM, "ActivityManager",
            &format!("Started unlocking user {id}"));
        self.unlock_started.store(uptime_millis(), Ordering::Release);
        Ok(())
    }

    fn on_progress(&self, id: i32, progress: i32, _: &Arc<ProgressExtras>) -> binder::Result<()> {
        native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM, "ActivityManager",
            &format!("Unlocking user {id} progress {progress}"));
        Ok(())
    }

    fn on_finished(&self, id: i32) -> binder::Result<()> {
        let duration = uptime_millis().wrapping_sub(self.unlock_started.load(Ordering::Acquire));
        let label = if id == 0 { "SystemUserUnlock".to_owned() } else { format!("User{id}Unlock") };
        // TimingsTraceAndSlog inherits TimingsTraceLog.logDuration: Slog.v, no traceBegin.
        native_framework::native_log_output::verbose(native_framework::native_log_output::SYSTEM, "SystemServerTiming",
            &format!("{label} took to complete: {duration}ms"));
        Ok(())
    }
}

pub(super) fn new_reporter(id: i32) -> Result<Arc<ProgressReporter>, CallbackFailure> {
    let reporter = Arc::new(ProgressReporter::new(id));
    let listener = ProgressListener::new(Arc::new(UserProgressListener {
        unlock_started: AtomicU64::new(0),
    }));
    reporter.add_listener(Some(&listener))?;
    Ok(reporter)
}
