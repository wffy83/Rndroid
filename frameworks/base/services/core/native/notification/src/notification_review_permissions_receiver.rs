// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ReviewNotificationPermissionsReceiver's registered callback and seven-day reschedule path.
//!
//! NMS owns registration, receiver identity, and its field lifetime. This class uses the same
//! delivered Context for JobScheduler, Settings and NotificationManager at the original call
//! positions; it does not keep a second review-notification state machine.

use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver, ReceiverCallbackError,
};
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::IntentFilter;
use native_framework::native_job_info::JobInfoBuilder;
use once_cell::sync::Lazy;

const TAG: &str = "ReviewNotifPermissions";
const NOTIFICATION_SERVICE_TAG: &str = "NotificationService";
const REMIND: &str = "REVIEW_NOTIF_ACTION_REMIND";
const DISMISS: &str = "REVIEW_NOTIF_ACTION_DISMISS";
const CANCELED: &str = "REVIEW_NOTIF_ACTION_CANCELED";
const SETTING: &str = "review_permissions_notification_state";
const UNKNOWN: i32 = -1;
const SHOULD_SHOW: i32 = 0;
const USER_INTERACTED: i32 = 1;
const DISMISSED: i32 = 2;
const RESHOWN: i32 = 3;
const JOB_ID: i32 = 225_373_531;
const JOB_SERVICE: &str = "com.android.server.notification.ReviewNotificationPermissionsJobService";
const JOB_RESCHEDULE_TIME_MS: i64 = 1_000 * 60 * 60 * 24 * 7;
const NOTE_REVIEW_NOTIFICATION_PERMISSIONS: i32 = 71;

// ReviewNotificationPermissionsReceiver.DEBUG is a static final sampled at class initialization,
// not a dynamic recheck on every broadcast. `new` forces this initialization before returning.
static DEBUG: Lazy<bool> = Lazy::new(|| native_framework::native_log_output::is_loggable(TAG, 3));

fn null_job_scheduler() -> CallbackFailure {
    CallbackFailure::new(binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER,
        Some("ReviewNotificationPermissionsJobService JobScheduler is null"),
    ))
}

/// Original registered receiver object; NMS retains the identity and registration lifetime.
pub(in crate::notification_manager_service) struct ReviewNotificationPermissionsReceiver {
    context: NativeApplicationContext,
    settings: NativeSettingsIntClient,
}

impl ReviewNotificationPermissionsReceiver {
    /// Class initialization samples DEBUG once; no service is fetched by this constructor.
    pub(in crate::notification_manager_service) fn new(
        context: NativeApplicationContext,
        settings: NativeSettingsIntClient,
    ) -> Self {
        let _ = *DEBUG;
        Self { context, settings }
    }

    /// Original getFilter action insertion order; NMS chooses the registration flags/Handler.
    pub(in crate::notification_manager_service) fn get_filter() -> IntentFilter {
        let mut filter = IntentFilter::default();
        filter.add_action(REMIND);
        filter.add_action(DISMISS);
        filter.add_action(CANCELED);
        filter
    }

    fn reschedule_notification(&self) -> Result<(), CallbackFailure> {
        // ReviewNotificationPermissionsJobService.scheduleJob: getSystemService first, then
        // ComponentName(context, class), Builder fields in call order, build, and schedule.
        let scheduler = self.context.job_scheduler()?;
        let package = self.context.package_name();
        let mut builder = JobInfoBuilder::new(JOB_ID, Some((&package, JOB_SERVICE)));
        builder.set_persisted(true);
        builder
            .set_minimum_latency(JOB_RESCHEDULE_TIME_MS);
        let job = builder
            .build(
                native_compatibility_client::is_change_enabled(194_532_703),
                native_compatibility_client::is_change_enabled(253_665_015),
            )
            .map_err(native_framework::native_job_info::Error::into_callback_failure)?;
        // A nullable `jobScheduler` is dereferenced only after ComponentName and the complete
        // JobInfo.Builder path. Their side effects and errors precede the original NPE.
        let scheduler = scheduler.ok_or_else(null_job_scheduler)?.client();
        // The original void scheduleJob ignores JobScheduler.schedule's integer result.
        let _ = scheduler.schedule(&job).map_err(CallbackFailure::new)?;
        if *DEBUG {
            let date = native_java_time_sdk::LocalDateTime::now()?
                .plus_millis(JOB_RESCHEDULE_TIME_MS)?
                .iso_string();
            native_framework::native_log_output::debug_record(
                native_framework::native_log_output::SYSTEM,
                TAG,
                &format!("Scheduled review permissions notification for on or after: {date}"),
            );
        }
        Ok(())
    }

    fn cancel_notification(&self) -> Result<(), CallbackFailure> {
        let manager = self
            .context
            .notification_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if let Some(manager) = manager {
            manager.cancel_as_user(
                Some(NOTIFICATION_SERVICE_TAG),
                NOTE_REVIEW_NOTIFICATION_PERMISSIONS,
                self.context.user_id() as i32,
            )
        } else {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM,
                TAG,
                "could not cancel notification: NotificationManager not found",
            );
            Ok(())
        }
    }

    fn put_state(&self, value: i32) -> Result<(), CallbackFailure> {
        // Settings.Global.putInt's boolean result is ignored by the original receiver.
        let _ = self.settings.global_put_int(SETTING, value)?;
        Ok(())
    }
}

impl NativeBroadcastReceiver for ReviewNotificationPermissionsReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _result: &mut BroadcastPendingResult,
    ) -> Result<(), ReceiverCallbackError> {
        // Java calls `action.equals(...)`; null is a NullPointerException, not an unknown
        // action that silently returns. The registered filter normally supplies an action.
        let action = delivery.intent.action.as_deref().ok_or_else(|| {
            ReceiverCallbackError::from(binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("ReviewNotificationPermissionsReceiver action is null"),
            ))
        })?;
        match action {
            REMIND => {
                self.reschedule_notification()
                    .map_err(ReceiverCallbackError::Original)?;
                self.put_state(USER_INTERACTED)
                    .map_err(ReceiverCallbackError::Original)?;
                self.cancel_notification()
                    .map_err(ReceiverCallbackError::Original)?;
            }
            DISMISS => {
                self.put_state(DISMISSED)
                    .map_err(ReceiverCallbackError::Original)?;
                self.cancel_notification()
                    .map_err(ReceiverCallbackError::Original)?;
            }
            CANCELED => {
                let state = self
                    .settings
                    .global(SETTING, UNKNOWN)
                    .map_err(ReceiverCallbackError::Original)?;
                if state == SHOULD_SHOW {
                    self.reschedule_notification()
                        .map_err(ReceiverCallbackError::Original)?;
                    self.put_state(USER_INTERACTED)
                        .map_err(ReceiverCallbackError::Original)?;
                } else if state == RESHOWN {
                    self.put_state(USER_INTERACTED)
                        .map_err(ReceiverCallbackError::Original)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
