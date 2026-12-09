// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NotificationRecordLoggerImpl cancellation UiEvent path.
//!
//! The same logger's lazy posted-report construction is in notification_post_report, called
//! by the reached PostNotificationRunnable before its one listener/finish/atom Runnable.

use native_framework::native_ui_event_logger::UiEventLoggerImpl;
use native_framework::native_handler_runtime::CallbackFailure;

/// One original logger instance. Its UiEventLoggerImpl is retained for the separate event
/// methods; posting a NotificationReported atom itself never emits a UiEventReported atom.
pub(in crate::notification_manager_service) struct NotificationRecordLoggerImpl {
    _ui_event_logger: UiEventLoggerImpl,
}

impl NotificationRecordLoggerImpl {
    /// Original cancellation uses UiEventReported only, not the posted atom/report builder.
    pub(in crate::notification_manager_service) fn log_notification_cancelled(&self, uid: i32, package: &str,
        instance: Option<i32>, reason: i32, surface: i32) -> Result<(), CallbackFailure> {
        const EVENTS: [i32; 22] = [0, 164, 165, 166, 167, 168, 169, 170, 171, 172,
            173, 174, 175, 176, 177, 178, 179, 180, 181, 182, 1261, 1262];
        let mut unexpected = None;
        let event = if surface == -1 {
            unexpected = Some(format!("Unexpected surface: {surface} with reason {reason}"));
            0
        } else if reason == 2 {
            match surface {
                0 => 165, 1 => 190, 2 => 191, 3 => 192, 4 => 1228, 5 => 193,
                _ => { unexpected = Some(format!("Unexpected surface: {surface} with reason {reason}")); 0 }
            }
        } else if (1..=21).contains(&reason) {
            EVENTS[reason as usize]
        } else if reason == 22 { 906 }
        else { unexpected = Some(format!("Unexpected reason: {reason} with surface {surface}")); 0 };
        if let Some(message) = unexpected {
            // Original Log.wtf (main buffer), including the RuntimeInit side effect.
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::MAIN, "NotificationRecordLogger", &message)
                .map_err(CallbackFailure::new)?;
        }
        self._ui_event_logger.log_with_instance_id(event, uid, package, instance);
        Ok(())
    }

    pub(in crate::notification_manager_service) fn new() -> Self {
        Self {
            _ui_event_logger: UiEventLoggerImpl::new(),
        }
    }

}
