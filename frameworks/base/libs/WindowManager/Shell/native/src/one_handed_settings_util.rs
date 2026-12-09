// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Reached original OneHandedSettingsUtil calls, delegated to the one Frame Settings owner.
use native_context_content_sdk::{ContentResolver, ContentUri, NativeContentObserverTransport};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub(crate) mod resources {
    include!(concat!(env!("OUT_DIR"), "/one_handed_resource_ids.rs"));
}
/// Original empty helper constructor; this class owns no Settings cache/provider.
pub struct OneHandedSettingsUtil;
impl OneHandedSettingsUtil {
    /// Original implicit Object constructor has no database or observer side effect.
    pub fn new() -> Arc<Self> { Arc::new(Self) }
    /// Original Secure.getIntForUser(ONE_HANDED_MODE_ENABLED,0,user)==1.
    pub fn enabled(&self, resolver: &ContentResolver, user: i32) -> Result<bool, CallbackFailure> {
        read_int(resolver, "one_handed_mode_enabled", 0, user).map(|value| value == 1)
    }
    /// Original Secure.getIntForUser(SWIPE_BOTTOM_TO_NOTIFICATION_ENABLED,0,user)==1.
    pub fn swipe_to_notification(&self, resolver: &ContentResolver, user: i32)
        -> Result<bool, CallbackFailure> {
        read_int(resolver, "swipe_bottom_to_notification_enabled", 0, user).map(|value| value == 1)
    }
    /// Original Secure.getIntForUser(TAPS_APP_TO_EXIT,1,user)==1.
    pub fn taps_app_to_exit(&self, resolver: &ContentResolver, user: i32)
        -> Result<bool, CallbackFailure> {
        read_int(resolver, "taps_app_to_exit", 1, user).map(|value| value == 1)
    }
    /// Original timeout read defaults to eight seconds, without an enum/range check.
    pub fn timeout(&self, resolver: &ContentResolver, user: i32) -> Result<i32, CallbackFailure> {
        read_int(resolver, "one_handed_mode_timeout", 8, user)
    }
    /// Original software-target read short-circuits before the hardware-target read.
    /// The class-declared ComponentName's actual getShortClassName is OneHandedMode.
    pub fn shortcut_enabled(&self, resolver: &ContentResolver, user: i32)
        -> Result<bool, CallbackFailure> {
        let software = native_settings_app_sdk::secure_string_for_user(
            &resolver.resolver_client(), "accessibility_button_targets", user)?;
        if software.as_deref().map_or(false, |value| !value.is_empty() && value.contains("OneHandedMode")) {
            return Ok(true);
        }
        let hardware = native_settings_app_sdk::secure_string_for_user(
            &resolver.resolver_client(), "accessibility_shortcut_target_service", user)?;
        Ok(hardware.as_deref().map_or(false,
            |value| !value.is_empty() && value.contains("OneHandedMode")))
    }
    /// Original Secure.putIntForUser(ONE_HANDED_MODE_ACTIVATED,state,user).
    pub fn set_activated(&self, resolver: &ContentResolver, state: i32, user: i32)
        -> Result<bool, CallbackFailure> {
        native_settings_app_sdk::secure_put_int_for_user(
            &resolver.resolver_client(), "one_handed_mode_activated", state, user)
    }
    /// Original shortcut activation reads Secure.getIntForUser(...,0,user)==1.
    pub fn activated(&self, resolver: &ContentResolver, user: i32)
        -> Result<bool, CallbackFailure> {
        read_int(resolver, "one_handed_mode_activated", 0, user).map(|value| value == 1)
    }
    /// Original shortcut auto-enable writes through the same Settings owner.
    pub fn set_enabled(&self, resolver: &ContentResolver, enabled: i32, user: i32)
        -> Result<bool, CallbackFailure> {
        native_settings_app_sdk::secure_put_int_for_user(
            &resolver.resolver_client(), "one_handed_mode_enabled", enabled, user)
    }
    /// Original getUriFor BEFORE the nullable-resolver test and explicit-user registration.
    /// This selected caller supplies a nonnull key and its actual observer allocation.
    pub fn register_key_observer(&self, key: &str, resolver: Option<&ContentResolver>,
        observer: Arc<NativeContentObserverTransport>, user: i32)
        -> Result<ContentUri, CallbackFailure> {
        let uri = native_settings_app_sdk::secure_uri_for(key);
        let uri = ContentUri::from_uri(&uri)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        if let Some(resolver) = resolver {
            resolver.register_content_observer_for_user(&uri, false, observer, user)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
        }
        Ok(uri)
    }
    /// Original nonnull resolver unregister call; no new observer is manufactured.
    pub fn unregister_key_observer(&self, resolver: Option<&ContentResolver>,
        observer: &Arc<NativeContentObserverTransport>) -> Result<(), CallbackFailure> {
        if let Some(resolver) = resolver {
            resolver.unregister_content_observer(observer)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
        }
        Ok(())
    }
    /// Original getResources().getInteger at this actual helper call.
    pub fn transition_duration(&self, context: &Context) -> Result<i32, CallbackFailure> {
        crate::display_layout::context_resources(context)?
            .integer(resources::CONFIG_ONE_HANDED_TRANSLATE_ANIMATION_DURATION)
            .map_err(|original| original.into_callback_failure())
    }
    /// Original getResources().getFraction(offset,1,1), not a cached normalized value.
    pub fn translation_fraction(&self, context: &Context) -> Result<f32, CallbackFailure> {
        crate::display_layout::context_resources(context)?
            .fraction(resources::CONFIG_ONE_HANDED_OFFSET, 1, 1)
            .map_err(|original| original.into_callback_failure())
    }
}
fn read_int(resolver: &ContentResolver, key: &str, fallback: i32, user: i32)
    -> Result<i32, CallbackFailure> {
    native_settings_app_sdk::secure_int_for_user(&resolver.resolver_client(), key, fallback, user)
}
