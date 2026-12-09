// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! `com.android.internal.notification.SystemNotificationChannels` on the system Context.
//! The service and channel values retain their original owners; this module owns the two
//! SystemServer calls and their in-method order, not a duplicate channel registry.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_audio_attributes::AudioAttributes;
use crate::native_context_impl::NativeApplicationContext;
use native_handler_runtime::CallbackFailure;
use crate::native_notification_channel::NotificationChannel;

mod ids { include!(concat!(env!("OUT_DIR"), "/system_notification_channel_resource_ids.rs")); }

fn status(error: binder::Status) -> CallbackFailure {
    native_binder_death::failure::status_to_callback_failure(error)
}
fn local(error: impl std::fmt::Display) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error.to_string()))
}
fn require_manager(manager: Option<crate::native_context_impl::NativeContextNotificationManager>)
    -> Result<crate::native_context_impl::NativeContextNotificationManager, CallbackFailure> {
    manager.ok_or_else(|| status(
        binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
            Some("Context NotificationManager is null"))))
}
fn resource_string(context: &NativeApplicationContext, label: u32)
    -> Result<Vec<u16>, CallbackFailure> {
    let resources = context.context_resources().map_err(|error| error.into_callback_failure())?
        .ok_or_else(|| status(binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, None::<&str>)))?;
    // Keep the full Resources CharSequence and its original String result
    // through toString, copying its exact UTF-16 only after that call returns.
    let text = resources.text_sequence(label)?;
    let string = text.to_string_value()?;
    Ok(string.as_units().to_vec())
}
fn channel(context: &NativeApplicationContext, name: &str, label: u32, importance: i32)
    -> Result<NotificationChannel, CallbackFailure> {
    let text = resource_string(context, label)?;
    Ok(NotificationChannel::from_utf16(Some(name.to_utf16_vec()), Some(text), importance))
}

fn device_admin_channel_name(context: &NativeApplicationContext, fallback_resource: u32,
    device_config: &dyn native_device_config_read::DeviceConfigInterface)
    -> Result<Option<Vec<u16>>, CallbackFailure> {
    let device_policy = context.device_policy_manager().map_err(status)?.ok_or_else(|| status(
        binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
            Some("Context DevicePolicyManager is null"))))?;
    device_policy.resources().get_string("Core.NOTIFICATION_CHANNEL_DEVICE_ADMIN",
        || device_config.get_boolean("device_policy_manager", "disable_resources_updatability", false)
            .map_err(status),
        || resource_string(context, fallback_resource).map(Some))
}

/// Three separate delete calls precede createAll.  A failed call stops the original sequence.
pub fn remove_deprecated(context: &NativeApplicationContext) -> Result<(), CallbackFailure> {
    let manager = require_manager(context.notification_manager().map_err(status)?)?;
    manager.delete_notification_channel("VIRTUAL_KEYBOARD")?;
    manager.delete_notification_channel("DEVICE_ADMIN")?;
    manager.delete_notification_channel("SYSTEM_CHANGES")
}

/// Creates the original ordered list and sends exactly one createNotificationChannels call.
/// The DevicePolicy resource query occurs midway through list construction, not in Host.
pub fn create_all(context: &NativeApplicationContext,
    device_config: &dyn native_device_config_read::DeviceConfigInterface) -> Result<(), CallbackFailure> {
    // Retain the original nullable receiver across argument/list construction. Java does not
    // dereference nm until createNotificationChannels, after resource and DPMS evaluation.
    let manager = context.notification_manager().map_err(status)?;
    let mut channels = Vec::with_capacity(22);

    let mut physical = channel(context, "PHYSICAL_KEYBOARD",
        ids::NOTIFICATION_CHANNEL_PHYSICAL_KEYBOARD, 2)?;
    physical.blockable_system = true;
    channels.push(physical);
    channels.push(channel(context, "SECURITY", ids::NOTIFICATION_CHANNEL_SECURITY, 2)?);
    let mut car = channel(context, "CAR_MODE", ids::NOTIFICATION_CHANNEL_CAR_MODE, 2)?;
    car.blockable_system = true;
    channels.push(car);
    channels.push(channel(context, "ACCOUNT", ids::NOTIFICATION_CHANNEL_ACCOUNT, 2)?);
    let mut developer = channel(context, "DEVELOPER", ids::NOTIFICATION_CHANNEL_DEVELOPER, 2)?;
    developer.blockable_system = true;
    channels.push(developer);
    let important = channel(context, "DEVELOPER_IMPORTANT",
        ids::NOTIFICATION_CHANNEL_DEVELOPER_IMPORTANT, 4)?;
    // AOSP mistakenly calls `developer.setBlockable(true)` again here, not `important`.
    // The existing `developer` element remains blockable; important is not.
    channels.push(important);
    channels.push(channel(context, "UPDATES", ids::NOTIFICATION_CHANNEL_UPDATES, 2)?);
    let mut network = channel(context, "NETWORK_STATUS", ids::NOTIFICATION_CHANNEL_NETWORK_STATUS, 2)?;
    network.blockable_system = true;
    channels.push(network);
    let mut network_alerts = channel(context, "NETWORK_ALERTS",
        ids::NOTIFICATION_CHANNEL_NETWORK_ALERTS, 4)?;
    network_alerts.blockable_system = true;
    channels.push(network_alerts);
    let mut network_available = channel(context, "NETWORK_AVAILABLE",
        ids::NOTIFICATION_CHANNEL_NETWORK_AVAILABLE, 2)?;
    network_available.blockable_system = true;
    channels.push(network_available);
    channels.push(channel(context, "VPN", ids::NOTIFICATION_CHANNEL_VPN, 2)?);

    let admin_label = device_admin_channel_name(context, ids::NOTIFICATION_CHANNEL_DEVICE_ADMIN, device_config)?;
    channels.push(NotificationChannel::from_utf16(
        Some("DEVICE_ADMIN_ALERTS".to_utf16_vec()), admin_label, 4));

    channels.push(channel(context, "ALERTS", ids::NOTIFICATION_CHANNEL_ALERTS, 3)?);
    channels.push(channel(context, "RETAIL_MODE", ids::NOTIFICATION_CHANNEL_RETAIL_MODE, 2)?);
    channels.push(channel(context, "USB", ids::NOTIFICATION_CHANNEL_USB, 1)?);
    let mut foreground = channel(context, "FOREGROUND_SERVICE",
        ids::NOTIFICATION_CHANNEL_FOREGROUND_SERVICE, 2)?;
    foreground.blockable_system = true;
    channels.push(foreground);
    let mut heavy = channel(context, "HEAVY_WEIGHT_APP",
        ids::NOTIFICATION_CHANNEL_HEAVY_WEIGHT_APP, 3)?;
    heavy.show_badge = false;
    heavy.sound = None;
    heavy.audio_attributes = Some(AudioAttributes::from_usage_content_flags(10, 4, 0)
        .map_err(local)?);
    channels.push(heavy);
    let mut changes = channel(context, "SYSTEM_CHANGES_ALERTS",
        ids::NOTIFICATION_CHANNEL_SYSTEM_CHANGES, 3)?;
    changes.sound = None;
    changes.audio_attributes = Some(AudioAttributes::from_usage_content_flags(5, 4, 0)
        .map_err(local)?);
    channels.push(changes);
    channels.push(channel(context, "DO_NOT_DISTURB",
        ids::NOTIFICATION_CHANNEL_DO_NOT_DISTURB, 2)?);
    let mut magnification = channel(context, "ACCESSIBILITY_MAGNIFICATION",
        ids::NOTIFICATION_CHANNEL_ACCESSIBILITY_MAGNIFICATION, 4)?;
    magnification.blockable_system = true;
    channels.push(magnification);
    channels.push(channel(context, "ACCESSIBILITY_SECURITY_POLICY",
        ids::NOTIFICATION_CHANNEL_ACCESSIBILITY_SECURITY_POLICY, 2)?);
    channels.push(channel(context, "ABUSIVE_BACKGROUND_APPS",
        ids::NOTIFICATION_CHANNEL_ABUSIVE_BG_APPS, 2)?);
    require_manager(manager)?.create_notification_channels(&mut channels)
}
