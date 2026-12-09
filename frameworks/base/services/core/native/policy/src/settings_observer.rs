// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/vr/SettingsObserver.java
// Copyright (C) 2016 The Android Open Source Project

//! PhoneWindowManager.SettingsObserver: one Handler/ContentObserver Binder, fourteen URIs,
//! and immediate updateSettings under the original Policy mLock.

use super::{resources, PhoneWindowManager, SettingsNamespace};
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverRegistration,
    NativeContentObserverTransport};
use native_framework::native_content_settings_client::NativePolicySettingsClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use std::{io, sync::{Arc, Mutex, Weak}};

use SettingsNamespace::{Global, Secure, System};

const USER_CURRENT: i32 = -2;
const OBSERVED: [(SettingsNamespace, &str); 14] = [
    (System, "end_button_behavior"),
    (Secure, "incall_power_button_behavior"),
    (Secure, "incall_back_button_behavior"),
    (Secure, "wake_gesture_enabled"),
    (System, "screen_off_timeout"),
    (Secure, "default_input_method"),
    (Secure, "volume_hush_gesture"),
    (Secure, "system_navigation_keys_enabled"),
    (Global, "power_button_long_press"),
    (Global, "power_button_long_press_duration_ms"),
    (Global, "power_button_very_long_press"),
    (Global, "key_chord_power_volume_up"),
    (Global, "power_button_suppression_delay_after_gesture_wake"),
    (Secure, "stylus_buttons_enabled"),
];

pub(super) struct SettingsObserver {
    owner: Weak<PhoneWindowManager>,
    context: NativeApplicationContext,
    settings: NativePolicySettingsClient,
    handler: Handler,
    transport: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    registration: Mutex<Option<ContentObserverRegistration>>,
}

impl SettingsObserver {
    pub(super) fn settings(&self) -> NativePolicySettingsClient { self.settings.clone() }
    /// Java `new SettingsObserver(mHandler)` performs no provider lookup or registration.
    pub fn new(owner: &Arc<PhoneWindowManager>, handler: Handler,
        context: &NativeApplicationContext, settings: NativePolicySettingsClient)
        -> Result<Arc<Self>, String> {
        Ok(Arc::new(Self { owner: Arc::downgrade(owner), context: context.clone(), settings,
            handler, transport: Mutex::new(None), registration: Mutex::new(None) }))
    }

    pub fn observe(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let resolver = self.context.content_resolver()?;
        if !self.settings.matches_resolver(&resolver) {
            return Err("PhoneWindowManager.SettingsObserver requires the same Context resolver".into());
        }
        let target_sdk = self.context.application_target_sdk()?;
        let owner = self.owner.clone();
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::new(&self.handler),
            Arc::new(move |_change| {
                let Some(policy) = owner.upgrade() else { return Ok(()); };
                let observer = policy.init_state.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).settings_observer.clone();
                if let Some(observer) = observer {
                    observer.on_change()?;
                }
                Ok(())
            }),
        ).map_err(native_framework::native_content_runtime::ContentError::into_callback_failure)?;
        *self.transport.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(observer.clone());
        let service = native_framework::native_content_adapter::framework_content_service()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        // Each completed registration remains in this field before the next Binder call. A
        // later failure does not undo earlier Java ContentResolver registrations.
        for (namespace, name) in OBSERVED {
            let next = self.settings.register_observer_uri(service.clone(), observer.clone(),
                namespace, name, target_sdk)?;
            if let Some(next) = next {
                let mut slot = self.registration.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *slot = Some(match slot.take() {
                    Some(previous) => ContentObserverRegistration::merge(previous, next),
                    None => next,
                });
            }
        }
        let policy = self.owner.upgrade().ok_or("PhoneWindowManager owner was released")?;
        policy.update_settings(&self.settings)?;
        Ok(())
    }

    // Original onChange ignores selfChange. Both ContentObserver dispatch and
    // the USER_SWITCHED receiver execute this same body on their existing thread.
    pub(super) fn on_change(&self) -> Result<(), CallbackFailure> {
        let policy = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::BrokenPipe, "Policy Settings observer owner retired")))?;
        policy.update_settings(&self.settings)?;
        let funcs = policy.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .funcs.as_ref().and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::BrokenPipe,
                "Policy Settings WMS owner retired")))?;
        funcs.update_rotation(false, false)
    }
}

impl PhoneWindowManager {
    pub(super) fn update_settings(&self, settings: &NativePolicySettingsClient) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        let mut update_rotation = false;
        let endcall = settings.int_for_user_original(System, "end_button_behavior", 2, USER_CURRENT)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .endcall_behavior = endcall;
        let incall_power = settings.int_for_user_original(Secure, "incall_power_button_behavior", 1, USER_CURRENT)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .incall_power_behavior = incall_power;
        let incall_back = settings.int_for_user_original(Secure, "incall_back_button_behavior", 0, USER_CURRENT)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .incall_back_behavior = incall_back;
        let navigation = settings.int_for_user_original(Secure, "system_navigation_keys_enabled", 0,
            USER_CURRENT)? == 1;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .system_navigation_keys_enabled = navigation;
        let mut ringer = settings.int_for_user_original(Secure, "volume_hush_gesture", 0, USER_CURRENT)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ringer_toggle_chord = ringer;
        let suppression = settings.global_int_original("power_button_suppression_delay_after_gesture_wake", 800)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .power_button_suppression_delay_millis = suppression;
        let context = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .context.clone().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        if !context.context_boolean_classified(resources::CONFIG_VOLUMEHUSHGESTUREENABLED)
            .map_err(|error| error.into_callback_failure())? {
            ringer = 0;
            self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .ringer_toggle_chord = ringer;
        }
        let wake_enabled = settings.int_for_user_original(Secure, "wake_gesture_enabled", 0,
            USER_CURRENT)? != 0;
        let changed = {
            let mut state = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let changed = state.wake_gesture_enabled_setting != wake_enabled;
            if changed { state.wake_gesture_enabled_setting = wake_enabled; }
            changed
        };
        if changed {
            self.update_wake_gesture_listener_lp(settings)?;
        }
        let timeout = settings.int_for_user_original(System, "screen_off_timeout", 0, USER_CURRENT)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .lock_screen_timeout = timeout;
        let input_method = settings.secure_string_for_user_original("default_input_method", USER_CURRENT)?;
        let has_soft_input = input_method.map_or(false, |value| !value.is_empty());
        {
            let mut state = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.has_soft_input != has_soft_input {
                state.has_soft_input = has_soft_input;
                update_rotation = true;
            }
        }
        let long_default = context.context_integer_classified(resources::CONFIG_LONGPRESSONPOWERBEHAVIOR)
            .map_err(|error| error.into_callback_failure())?;
        let long_press = settings.global_int_original("power_button_long_press", long_default)?;
        let very_long_default = context.context_integer_classified(resources::CONFIG_VERYLONGPRESSONPOWERBEHAVIOR)
            .map_err(|error| error.into_callback_failure())?;
        let very_long = settings.global_int_original("power_button_very_long_press", very_long_default)?;
        {
            let mut state = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.long_press_on_power_behavior != long_press
                || state.very_long_press_on_power_behavior != very_long {
                state.long_press_on_power_behavior = long_press;
                state.very_long_press_on_power_behavior = very_long;
            }
        }
        let assistant_default = context.context_integer_classified(resources::CONFIG_LONGPRESSONPOWERDURATIONMS)
            .map_err(|error| error.into_callback_failure())?;
        let assistant_duration = settings.global_long_original("power_button_long_press_duration_ms",
            i64::from(assistant_default))?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .long_press_on_power_assistant_timeout_ms = assistant_duration;
        let chord_default = context.context_integer_classified(resources::CONFIG_KEYCHORDPOWERVOLUMEUP)
            .map_err(|error| error.into_callback_failure())?;
        let chord = settings.global_int_original("key_chord_power_volume_up", chord_default)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .power_vol_up_behavior = chord;
        let stylus = settings.int_for_user_original(Secure, "stylus_buttons_enabled", 1,
            USER_CURRENT)? == 1;
        {
            let mut state = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.stylus_buttons_enabled = stylus;
            state.input_manager_internal.as_ref()
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
                .set_stylus_button_motion_events_enabled(stylus);
        }
        drop(_lock);
        if update_rotation {
            let funcs = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .funcs.as_ref().and_then(std::sync::Weak::upgrade)
                .ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::BrokenPipe,
                "Policy Settings WMS owner retired")))?;
            funcs.update_rotation(true, false)?;
        }
        Ok(())
    }

    /// Called with the original Policy mLock held. The short-circuit order is observable:
    /// no Global lid read is made while the setting is false or the display is awake, and
    /// no sensor query is made when a closed sleep-behavior lid excludes the gesture.
    fn should_enable_wake_gesture_lp(
        &self, settings: &NativePolicySettingsClient,
    ) -> Result<bool, CallbackFailure> {
        let enabled = self.init_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .wake_gesture_enabled_setting;
        if !enabled { return Ok(false); }
        let display_policy = self.default_display_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        if display_policy.is_awake() { return Ok(false); }
        const LID_BEHAVIOR_NONE: i32 = 0;
        const LID_BEHAVIOR_SLEEP: i32 = 1;
        const LID_CLOSED: i32 = 0;
        if settings.global_int_original("lid_behavior", LID_BEHAVIOR_NONE)? == LID_BEHAVIOR_SLEEP
            && display_policy.lid_state() == LID_CLOSED {
            return Ok(false);
        }
        let listener = self.init_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .wake_gesture_listener.as_ref().cloned()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        Ok(listener.is_supported())
    }

    /// Original updateWakeGestureListenerLp: use the retained Policy sensor/handler identity.
    pub(super) fn update_wake_gesture_listener_lp(
        &self, settings: &NativePolicySettingsClient,
    ) -> Result<(), CallbackFailure> {
        let enabled = self.should_enable_wake_gesture_lp(settings)?;
        let listener = self.init_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .wake_gesture_listener.as_ref().cloned()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        if enabled {
            listener.request_wake_up_trigger()
        } else {
            listener.cancel_wake_up_trigger()
        }
    }
}
