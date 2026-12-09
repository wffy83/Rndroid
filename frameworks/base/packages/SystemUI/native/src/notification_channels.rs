// Copyright (C) 2017 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original NotificationChannels, including the actual locale-change call.
//! Channels, attributes, Uri, Settings cache and manager remain Framework owners.
use crate::{application_resource_ids as ids, core_startable::{CoreStartable, StartableClass},
    dump_manager::Dumpable};
use native_application_client::InwardApplicationContext;
use native_audio_attributes_sdk::AudioAttributesBuilder;
use native_context_sdk::{Context, Error};
use native_handler_runtime::CallbackFailure;
use native_notification_channel_sdk::NotificationChannel;

pub struct NotificationChannels { context: InwardApplicationContext }
impl NotificationChannels {
    /// Original constructor only saves its selected Context; it does not create channels.
    pub fn new(context: InwardApplicationContext) -> Self { Self { context } }
    fn clean_up(context: &Context) -> Result<(), CallbackFailure> {
        context.notification_manager().map_err(Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .delete_notification_channel("GEN")
    }
}
impl Dumpable for NotificationChannels {}
impl CoreStartable for NotificationChannels {
    fn class_identity(&self) -> StartableClass {
        StartableClass { name: "com.android.systemui.util.NotificationChannels",
            simple_name: "NotificationChannels" }
    }
    fn start(&self) -> Result<(), CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        create_all(&context)?;
        Self::clean_up(&context)
    }
}

/// Original createAll. Every original getter remains at its evaluation point;
/// in particular a nullable manager is not dereferenced before constructing the list.
pub fn create_all(context: &Context) -> Result<(), CallbackFailure> {
    let manager = context.notification_manager().map_err(Error::into_callback_failure)?;
    let battery = channel(context, "BAT", ids::NOTIFICATION_CHANNEL_BATTERY, 5)?;
    let resolver = context.content_resolver().map_err(Error::into_callback_failure)?;
    let settings = native_settings_app_sdk::NativeAppContextSettingsClient::from_resolver_client(
        resolver.resolver_client(), context.registration_user_id())
        .map_err(native_content_error::ContentError::into_callback_failure)?;
    let sound_path = settings.global_string("low_battery_sound")
        .map_err(native_content_error::ContentError::into_callback_failure)?;
    // Java String concatenation preserves the literal "null" for an absent setting.
    let sound = native_uri_client::Uri::parse(Some(&format!("file://{}",
        sound_path.as_deref().unwrap_or("null")).encode_utf16().collect::<Vec<_>>()))?;
    let mut attributes = AudioAttributesBuilder::new()?;
    attributes.set_content_type(4)?.set_usage(10)?;
    battery.set_sound(Some(&sound), Some(&attributes.build()?))?;
    battery.set_blockable(true);

    let alerts = channel(context, "ALR", ids::NOTIFICATION_CHANNEL_ALERTS, 4)?;
    let instant = channel(context, "INS", ids::NOTIFICATION_CHANNEL_INSTANT, 1)?;
    let setup = channel(context, "STP", ids::NOTIFICATION_CHANNEL_SETUP, 3)?;
    setup.set_sound(None, None)?;
    // Original getString precedes the first isTv call, rather than being evaluated
    // inside a helper after computing the importance argument.
    let storage_name = string(context, ids::NOTIFICATION_CHANNEL_STORAGE)?;
    let storage_importance = if is_tv(context)? { 3 } else { 2 };
    let storage = NotificationChannel::new(Some(&units("DSK")), Some(&units(&storage_name)),
        storage_importance)?;
    let hint = channel(context, "HNT", ids::NOTIFICATION_CHANNEL_HINTS, 3)?;
    let screenshot = create_screenshot_channel(&string(context, ids::NOTIFICATION_CHANNEL_SCREENSHOT)?)?;
    let channels = [alerts, instant, setup, storage, screenshot, battery, hint];
    manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .create_notification_channels(&channels)?;

    // Original calls isTv again after the ordered list has been created.
    if is_tv(context)? {
        let tv = channel(context, "TVPIP", ids::NOTIFICATION_CHANNEL_TV_PIP, 5)?;
        manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .create_notification_channel(&tv)?;
    }
    Ok(())
}

fn create_screenshot_channel(name: &str) -> Result<NotificationChannel, CallbackFailure> {
    let screenshot = NotificationChannel::new(Some(&units("SCN_HEADSUP")), Some(&units(name)), 4)?;
    let mut attributes = AudioAttributesBuilder::new()?;
    attributes.set_usage(5)?;
    screenshot.set_sound(None, Some(&attributes.build()?))?;
    screenshot.set_blockable(true);
    Ok(screenshot)
}
fn channel(context: &Context, id: &str, name: u32, importance: i32)
    -> Result<NotificationChannel, CallbackFailure> {
    NotificationChannel::new(Some(&units(id)), Some(&units(&string(context, name)?)), importance)
}
fn string(context: &Context, id: u32) -> Result<String, CallbackFailure> {
    context.context_resources().map_err(|error| error.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .string(id).map_err(|error| error.into_callback_failure())
}
fn is_tv(context: &Context) -> Result<bool, CallbackFailure> {
    context.package_manager().map_err(Error::into_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .has_system_feature(Some("android.software.leanback"), 0)
        .map_err(Error::into_callback_failure)
}
fn units(value: &str) -> Vec<u16> { value.encode_utf16().collect() }
