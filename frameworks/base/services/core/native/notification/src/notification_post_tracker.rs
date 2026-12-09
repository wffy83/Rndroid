// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PostNotificationTracker lifetime across enqueue, post and the listener Runnable.
//!
//! No Drop cancellation is added: callers perform the original explicit finally cancellation,
//! and the listener Runnable finishes only after every prepared callback has returned normally.

use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{elapsed_realtime_millis, CallbackFailure};
use native_framework::native_power_manager_client::PowerWakeLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const TAG: &str = "NotificationService";

pub(in crate::notification_manager_service) struct PostNotificationTracker {
    start_time_ms: i64,
    wake_lock: Option<Arc<PowerWakeLock>>,
    ongoing: AtomicBool,
    // The caller supplies NMS's original class-initialized DBG, not a per-tracker property read.
    debug: bool,
}

impl PostNotificationTracker {
    pub(in crate::notification_manager_service) fn new(wake_lock: Option<Arc<PowerWakeLock>>, debug: bool) -> Self {
        let start_time_ms = elapsed_realtime_millis() as i64;
        let tracker = Self {
            start_time_ms,
            wake_lock,
            ongoing: AtomicBool::new(true),
            debug,
        };
        if debug {
            native_framework::native_log_output::debug_record(native_framework::native_log_output::SYSTEM, TAG,
                "PostNotification: Started");
        }
        tracker
    }

    pub(in crate::notification_manager_service) fn start_time_ms(&self) -> i64 {
        self.start_time_ms
    }

    fn release_wake_lock(&self) -> Result<(), CallbackFailure> {
        if let Some(wake_lock) = &self.wake_lock {
            // withCleanCallingIdentity restores the exact inbound identity on both outcomes.
            let _identity = BinderCallingIdentity::clear();
            wake_lock.release()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        }
        Ok(())
    }

    pub(in crate::notification_manager_service) fn cancel(&self) -> Result<(), CallbackFailure> {
        if !self.ongoing.swap(false, Ordering::AcqRel) {
            native_framework::native_log_wtf::wtf_stack(native_framework::native_log_output::MAIN, TAG,
                "cancel() called on already-finished tracker");
            return Ok(());
        }
        // The false assignment precedes WakeLock.release and remains visible after failure.
        self.release_wake_lock()?;
        if self.debug {
            let elapsed_time = (elapsed_realtime_millis() as i64)
                .wrapping_sub(self.start_time_ms);
            native_framework::native_log_output::debug_record(native_framework::native_log_output::SYSTEM, TAG,
                &format!("PostNotification: Abandoned after {elapsed_time} ms"));
        }
        Ok(())
    }

    pub(in crate::notification_manager_service) fn finish(&self) -> Result<i64, CallbackFailure> {
        // Original finish samples duration before checking mOngoing, including repeated calls.
        let elapsed_time = (elapsed_realtime_millis() as i64)
            .wrapping_sub(self.start_time_ms);
        if !self.ongoing.swap(false, Ordering::AcqRel) {
            native_framework::native_log_wtf::wtf_stack(native_framework::native_log_output::MAIN, TAG,
                "finish() called on already-finished tracker");
            return Ok(elapsed_time);
        }
        self.release_wake_lock()?;
        if self.debug {
            native_framework::native_log_output::debug_record(native_framework::native_log_output::SYSTEM, TAG,
                &format!("PostNotification: Finished in {elapsed_time} ms"));
        }
        Ok(elapsed_time)
    }
}
