// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatterySaverStateMachine's original two queued notification bodies.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError};

impl NativePowerAuthority {
    pub(super) fn battery_saver_show_notification(&self, sticky: bool) -> Result<(), PowerError> {
        let background = native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(|error| PowerError::Construction(CallbackFailure::new(error)))?;
        let power = self.self_reference.upgrade().expect("PMS original self reference");
        match background.executor().execute_fallible(move || {
            let result = power.battery_saver_notification_on_bg(sticky);
            result.map_err(|error| error.into_callback_failure())
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(PowerError::Construction(error)),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }

    fn battery_saver_notification_on_bg(&self, sticky: bool) -> Result<(), PowerError> {
        use crate::native_power::constructor_resources::r::*;
        use native_framework::{native_notification, native_notification_channel::NotificationChannel};
        let manager = self.construction.context.notification_manager().map_err(PowerError::Context)?;
        let (channel, channel_name, title_id, summary_id, id, timeout) = if sticky {
            ("battery_saver_channel", BATTERY_SAVER_NOTIFICATION_CHANNEL_NAME,
                BATTERY_SAVER_OFF_NOTIFICATION_TITLE, BATTERY_SAVER_CHARGED_NOTIFICATION_SUMMARY,
                1993, 12 * 60 * 60 * 1000)
        } else {
            ("dynamic_mode_notification", DYNAMIC_MODE_NOTIFICATION_CHANNEL_NAME,
                DYNAMIC_MODE_NOTIFICATION_TITLE, DYNAMIC_MODE_NOTIFICATION_SUMMARY, 1992, 0)
        };
        // Context.getText -> Channel constructor's name.toString. The complete returned text
        // lease covers the virtual String result and every failure, rather than flattening spans
        // before StringBlock has applied its original styles.
        let resources = self.construction.context.context_resources()
            .map_err(|error| PowerError::Construction(error.into_callback_failure()))?
            .ok_or_else(|| PowerError::Construction(
                native_framework::native_throwable_sdk::null_pointer_message(None)))?;
        let name = resource_string(&resources, channel_name)?;
        let mut channels = [NotificationChannel::from_utf16(
            Some(channel.to_utf16_vec()), Some(name), 3)];
        channels[0].set_sound(None, None);
        channels[0].set_blockable(true);
        let manager = manager.as_ref().ok_or_else(|| PowerError::Construction(
            native_framework::native_throwable_sdk::null_pointer_message(None)))?;
        manager.create_notification_channels(&mut channels).map_err(PowerError::Construction)?;

        // buildNotification starts with getResources again, then constructs the Intent and
        // PendingIntent BEFORE reading title/summary and constructing Notification.Builder.
        let resources = self.construction.context.context_resources()
            .map_err(|error| PowerError::Construction(error.into_callback_failure()))?;
        let mut intent = native_framework::native_intent::Intent::with_action("android.settings.BATTERY_SAVER_SETTINGS");
        intent.flags = 0x1000_8000; // NEW_TASK | CLEAR_TASK
        let pending = native_framework::native_pending_intent_client::get_activity_notification_update_current(
            &self.construction.context.for_application_attach(), 0, intent)
            .map_err(PowerError::Construction)?.map(|value| value.as_binder());
        let resources = resources.as_ref().ok_or_else(|| PowerError::Construction(
            native_framework::native_throwable_sdk::null_pointer_message(None)))?;
        let title = resource_string(resources, title_id)?;
        let summary = resource_string(resources, summary_id)?;
        let context = native_framework::native_service_context_client::BuilderContext::from_lease(
            native_framework::native_context_impl::base_notification_builder_context(&self.construction.context)
                .map_err(PowerError::Construction)?);
        let tint = context.tint_notification_action_buttons().map_err(PowerError::Construction)?;
        let night = context.enable_night_mode().map_err(PowerError::Construction)?
            && context.configuration_ui_mode().map_err(PowerError::Construction)? & 0x30 == 0x20;
        let target = context.with_application_info(|info| info.target_sdk).map_err(PowerError::Construction)?;
        let notification = native_notification::Builder::new(channel,
            self.construction.context.package_name(), target, tint, night)
            .small_icon(IC_BATTERY as i32).content_title(title).content_text(summary.clone())
            .content_intent(pending).big_text_style_with_text(Some(summary))
            .only_alert_once(true).auto_cancel(true).timeout_after(timeout).build();
        manager.notify_as_user(Some("BatterySaverStateMachine"), id, &notification, -1)
            .map_err(PowerError::Construction)
    }
}

fn resource_string(resources: &native_framework::native_system_resources_client::Resources, id: u32)
    -> Result<Vec<u16>, PowerError> {
    // The queued same-PMS owner and its Context remain strong through these synchronous
    // StringBlock/Application callbacks; no API-side object is impersonated by a raw pointer.
    let text = unsafe { native_framework::native_system_resources::resources_text(resources, id) }
        .map_err(PowerError::Construction)?;
    text.text().string_value().map(|value| value.as_ref().clone())
        .map_err(|error| PowerError::Construction(error))
}
