// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PreBootBroadcaster progress and ActivityManager's boot notifications on the original system
//! Context. NMS remains the Binder authority.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::user_bridge::PreBootProgressEffects;
use binder::{ExceptionCode, Status};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_notification::{Builder, VISIBILITY_PUBLIC};

mod ids {
    include!(concat!(env!("OUT_DIR"), "/pre_boot_notification_resource_ids.rs"));
}

const TAG: &str = "PreBootBroadcaster";
const NOTE_SYSTEM_UPGRADING: i32 = 13;
const SETTINGS_PACKAGE: &str = "com.android.settings";
const HELP_TRAMPOLINE: &str = "com.android.settings.HelpTrampoline";

fn binder_failure(status: Status) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(status)
}

fn null(message: &'static str) -> CallbackFailure {
    binder_failure(Status::new_exception_str(ExceptionCode::NULL_POINTER, Some(message)))
}

fn context_failure(error: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error))
}

/// Reads the original Builder construction resources from the caller's Context.
pub fn notification_builder(context: &NativeApplicationContext, channel: &str)
    -> Result<Builder, CallbackFailure> {
    let tint = context.context_boolean_classified(ids::CONFIG_TINTNOTIFICATIONACTIONBUTTONS)
        .map_err(CallbackFailure::new)?;
    let use_night = context.context_boolean_classified(ids::CONFIG_ENABLENIGHTMODE)
        .map_err(CallbackFailure::new)?;
    let night = use_night && (context.context_ui_mode().map_err(context_failure)? & 0x30) == 0x20;
    let target_sdk = context.application_target_sdk().map_err(context_failure)?;
    Ok(Builder::new(channel, context.package_name(), target_sdk, tint, night))
}

/// Posts ActivityManager's serial-console notification for all users.
pub fn show_console_notification(context: &NativeApplicationContext) -> Result<(), CallbackFailure> {
    const NOTE_SERIAL_CONSOLE_ENABLED: i32 = 55;
    developer_boot_notification(context, NOTE_SERIAL_CONSOLE_ENABLED,
        ids::CONSOLE_RUNNING_NOTIFICATION_TITLE, ids::CONSOLE_RUNNING_NOTIFICATION_MESSAGE, true)
}

/// Posts ActivityManager's one-boot MTE override notification for all users.
pub fn show_mte_override_notification(context: &NativeApplicationContext) -> Result<(), CallbackFailure> {
    const NOTE_MTE_OVERRIDE_ENABLED: i32 = 69;
    developer_boot_notification(context, NOTE_MTE_OVERRIDE_ENABLED,
        ids::MTE_OVERRIDE_NOTIFICATION_TITLE, ids::MTE_OVERRIDE_NOTIFICATION_MESSAGE, false)
}

fn developer_boot_notification(context: &NativeApplicationContext, id: i32,
    title_id: u32, message_id: u32, hide_timestamp: bool) -> Result<(), CallbackFailure> {
    let title = context.context_string_classified(title_id).map_err(CallbackFailure::new)?
        .to_utf16_vec();
    let message = context.context_string_classified(message_id).map_err(CallbackFailure::new)?
        .to_utf16_vec();
    let mut builder = notification_builder(context, "DEVELOPER")?.small_icon(ids::STAT_SYS_ADB as i32);
    if hide_timestamp {
        builder = builder.when(0);
    }
    let builder = builder.ongoing(true).ticker(title.clone());
    let color = context.context_color(ids::SYSTEM_NOTIFICATION_ACCENT_COLOR)
        .map_err(CallbackFailure::new)?;
    let notification = builder.color(color as i32).content_title(title).content_text(message)
        .visibility(VISIBILITY_PUBLIC).build();
    let manager = context.notification_manager().map_err(binder_failure)?
        .ok_or_else(|| null("Context NotificationManager is null"))?;
    manager.notify_as_user(None, id, &notification, -1)
}

/// The original AMS system Context is retained, not recreated for the broadcast user.  Java
/// obtains the NotificationManager before branching on SHOW/HIDE; both messages do the same.
pub struct PreBootNotificationEffect {
    context: NativeApplicationContext,
}

impl PreBootNotificationEffect {
    /// Binds the same AMS Context used by the original broadcaster's Handler.
    pub fn new(context: NativeApplicationContext) -> Self {
        Self { context }
    }

    fn manager(&self) -> Result<native_framework::native_context_impl::NativeContextNotificationManager, CallbackFailure> {
        self.context.notification_manager().map_err(binder_failure)?
            .ok_or_else(|| null("Context NotificationManager is null"))
    }
}

impl PreBootProgressEffects for PreBootNotificationEffect {
    fn show(&self, user_id: i32, max: usize, index: usize) -> Result<(), CallbackFailure> {
        // Java's Handler first resolves this Context-cached manager, then the title and
        // explicit Settings Activity.  A missing activity leaves contentIntent null.
        let manager = self.manager()?;
        let title = self.context.context_string_classified(ids::ANDROID_UPGRADING_NOTIFICATION_TITLE)
            .map_err(CallbackFailure::new)?;
        let pm = self.context.package_manager().map_err(binder_failure)?
            .ok_or_else(|| null("Context PackageManager is null"))?;
        let content_intent = if pm.resolve_explicit_activity(SETTINGS_PACKAGE, HELP_TRAMPOLINE)
            .map_err(binder_failure)?.is_some() {
            let abi = self.context.for_application_attach();
            native_framework::native_pending_intent_client::get_activity_immutable_help(&abi)?
                .map(|intent| intent.as_binder())
        } else { None };

        let mut builder = notification_builder(&self.context, "UPDATES")?
            .small_icon(ids::STAT_SYS_ADB as i32)
            .when(0)
            .ongoing(true)
            .ticker(title.to_utf16_vec());
        let accent = self.context.context_color(ids::SYSTEM_NOTIFICATION_ACCENT_COLOR)
            .map_err(CallbackFailure::new)?;
        builder = builder.color(accent as i32)
            .content_title(title.to_utf16_vec())
            .content_intent(content_intent)
            .visibility(VISIBILITY_PUBLIC)
            .progress(i32::try_from(max).map_err(CallbackFailure::new)?,
                i32::try_from(index).map_err(CallbackFailure::new)?, false);
        manager.notify_as_user(Some(TAG), NOTE_SYSTEM_UPGRADING, &builder.build(), user_id)
    }

    fn hide(&self, user_id: i32) -> Result<(), CallbackFailure> {
        self.manager()?.cancel_as_user(Some(TAG), NOTE_SYSTEM_UPGRADING, user_id)
    }
}
