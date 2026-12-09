// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/input/InputSettingsObserver.java
// Copyright (C) 2023 The Android Open Source Project

//! InputSettingsObserver's original one-map, one-ContentObserver, user-switch receiver path.
//! Registration precedes the immediate values pass. The reached native policy setters are real;
//! PointerIcon's reached cache reset is shared; FocusEventDebugView's true path remains gated.

use super::service_constructor::InputManagerService;
use super::{NativeInputManagerOwner, TAG};
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_framework::native_appops_framework_client::receiver_id_for_object;
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverRegistration, NativeContentObserverTransport,
};
use native_framework::native_content_settings_client::{InputObservedSetting, NativeInputSettingsClient};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_framework::native_intent::IntentFilter;
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, Weak};

const ACTION_USER_SWITCHED: &str = "android.intent.action.USER_SWITCHED";
type DeepPressEnabled = dyn Fn() -> Result<bool, String> + Send + Sync + 'static;

// Constructed once in InputManagerService's constructor, as Java's Map.ofEntries is.
// The same unmodified ten-entry map is traversed for registration and each complete update.
// Map.ofEntries does not promise a cross-process entry order; no source-order sort is imposed.
pub(super) struct InputSettingsObserver {
    context: NativeApplicationContext,
    handler: Handler,
    // Original InputSettingsObserver.mService strong process-lifetime root.
    service: Mutex<Option<Arc<InputManagerService>>>,
    native: Arc<NativeInputManagerOwner>,
    observed_settings: HashMap<String, InputObservedSetting>,
    settings: Mutex<Option<NativeInputSettingsClient>>,
    deep_press_enabled: Mutex<Option<Arc<DeepPressEnabled>>>,
    #[allow(dead_code)] // Retains the same ContentObserver Binder until Input owner release.
    transport: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    #[allow(dead_code)] // Drop unregisters the one observer identity across all ten URIs.
    registration: Mutex<Option<ContentObserverRegistration>>,
    #[allow(dead_code)] // Retains the LoadedApk receiver/dispatcher identity after registration.
    user_switch_receiver: Mutex<Option<NativeRegisteredReceiver>>,
}

struct UserSwitchReceiver {
    observer: Weak<InputSettingsObserver>,
}

impl NativeBroadcastReceiver for UserSwitchReceiver {
    fn on_receive(
        &mut self,
        _delivery: &BroadcastDelivery,
        _result: &mut BroadcastPendingResult,
    ) -> Result<(), ReceiverCallbackError> {
        let observer = self
            .observer
            .upgrade()
            .ok_or_else(|| ReceiverCallbackError::from("InputSettingsObserver was released"))?;
        observer
            .update_all("user switched")
            .map_err(ReceiverCallbackError::from)
    }
}

impl InputSettingsObserver {
    pub(super) fn new(
        context: NativeApplicationContext,
        handler: Handler,
        native: Arc<NativeInputManagerOwner>,
    ) -> Arc<Self> {
        let observed_settings = InputObservedSetting::ALL
            .into_iter()
            .map(|setting| (setting.uri(), setting))
            .collect();
        Arc::new(Self {
            context,
            handler,
            service: Mutex::new(None),
            native,
            observed_settings,
            settings: Mutex::new(None),
            transport: Mutex::new(None),
            deep_press_enabled: Mutex::new(None),
            registration: Mutex::new(None),
            user_switch_receiver: Mutex::new(None),
        })
    }

    pub(super) fn retain_service(&self, service: Arc<InputManagerService>) {
        *self
            .service
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(service);
    }

    /// Constructor-end publication failed before any Settings observer was registered. Drop
    /// only this same service backedge; a successful system_server retains it for process life.
    pub(super) fn release_service_after_failed_publication(
        &self, service: &Arc<InputManagerService>) -> bool {
        let retained = {
            let mut slot = self.service.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if slot.as_ref().map_or(false, |retained| Arc::ptr_eq(retained, service)) {
                slot.take()
            } else { None }
        };
        let released = retained.is_some();
        drop(retained); // Never drop the final service reference under the observer mutex.
        released
    }

    /// `registerAndUpdate`: register ten URIs using the same observer Binder, then the
    /// user-switch receiver on mHandler, then iterate this exact same map's values.
    /// Each successful external registration is retained before the next Binder call.
    pub(super) fn register_and_update(
        self: &Arc<Self>,
        thread: &NativeSystemActivityThread,
        settings: NativeInputSettingsClient,
        deep_press_enabled: Arc<DeepPressEnabled>,
    ) -> Result<(), String> {
        let resolver = self.context.content_resolver()?;
        if !settings.matches_resolver(&resolver) {
            return Err("InputSettingsObserver requires its Context's ContentResolver".into());
        }
        *self
            .settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(settings.clone());
        *self
            .deep_press_enabled
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(deep_press_enabled);
        let target_sdk = self.context.application_target_sdk()?;
        let owner = Arc::downgrade(self);
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(),
            HandlerExecutor::new(&self.handler),
            Arc::new(move |change| {
                let observer = owner.upgrade().ok_or_else(|| {
                    CallbackFailure::new(io::Error::new(
                        io::ErrorKind::Other,
                        "InputSettingsObserver was released",
                    ))
                })?;
                for uri in &change.uris {
                    observer.on_change(uri.encoded()).map_err(|error| {
                        CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error))
                    })?;
                }
                Ok(())
            }),
        )
        .map_err(|error| error.to_string())?;
        *self
            .transport
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(observer.clone());
        let service = native_framework::native_content_adapter::framework_content_service()
            .map_err(|error| error.to_string())?;
        for uri in self.observed_settings.keys() {
            let setting = self.observed_settings[uri];
            let next = settings.register_observer_uri(
                service.clone(),
                observer.clone(),
                setting,
                target_sdk,
            )?;
            if let Some(next) = next {
                let mut slot = self
                    .registration
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *slot = Some(match slot.take() {
                    Some(previous) => ContentObserverRegistration::merge(previous, next),
                    None => next,
                });
            }
        }

        let receiver_object = NativeBroadcastReceiverObject::new(Box::new(UserSwitchReceiver {
            observer: Arc::downgrade(self),
        }));
        let receiver = thread
            .broadcast_receiver_in_context(&self.context, &receiver_object, Some(&self.handler))
            .map_err(|error| error.to_string())?;
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_USER_SWITCHED);
        // ContextImpl's AppOps receiver ID uses this exact anonymous BroadcastReceiver
        // class and the stable identity of the one object passed to LoadedApk.
        let receiver_id = receiver_id_for_object(
            "com.android.server.input.InputSettingsObserver$1",
            receiver_object.identity_hash_code(),
        );
        let _sticky = receiver
            .register_filter(ReceiverRegistrationSpec {
                filter,
                package_name: self.context.package_name(),
                feature_id: None,
                receiver_id: Some(receiver_id),
                required_permission: None,
                user_id: 0,
                flags: 0,
            })
            .map_err(|error| error.to_string())?;
        *self
            .user_switch_receiver
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(receiver);
        self.update_all("just booted")
    }

    fn on_change(&self, uri: &str) -> Result<(), String> {
        let setting = self
            .observed_settings
            .get(uri)
            .ok_or_else(|| format!("InputSettingsObserver had no Consumer for URI {uri}"))?;
        self.update(*setting, "setting changed")
    }

    fn update_all(&self, reason: &str) -> Result<(), String> {
        for setting in self.observed_settings.values() {
            self.update(*setting, reason)?;
        }
        Ok(())
    }

    // InputSettingsObserver.java tests `opacity < 0 || opacity > 1`: NaN passes through to
    // Dispatcher. Range::contains would reject NaN and change that original error path.
    #[allow(clippy::manual_range_contains)]
    fn update(&self, setting: InputObservedSetting, reason: &str) -> Result<(), String> {
        use InputObservedSetting::*;
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            .ok_or("InputSettingsObserver has no shared Settings handle")?;
        let read_system = |fallback| {
            settings
                .system_int_for_current_user(setting.name(), fallback)
                .map_err(|error| error.to_string())
        };
        match setting {
            PointerSpeed => self.native.set_pointer_speed(read_system(0)?.clamp(-7, 7)),
            TouchpadPointerSpeed => self
                .native
                .set_touchpad_pointer_speed(read_system(0)?.clamp(-7, 7)),
            TouchpadNaturalScrolling => self
                .native
                .set_touchpad_natural_scrolling_enabled(read_system(1)? != 0),
            TouchpadTapToClick => self
                .native
                .set_touchpad_tap_to_click_enabled(read_system(1)? != 0),
            TouchpadRightClickZone => self
                .native
                .set_touchpad_right_click_zone_enabled(read_system(0)? != 0),
            ShowTouches => self.native.set_show_touches(read_system(0)? != 0),
            AccessibilityLargePointerIcon => {
                let value = settings
                    .secure_int_for_current_user(setting.name(), 0)
                    .map_err(|error| error.to_string())?;
                native_framework::set_use_large_pointer_icons(value == 1);
                self.native.reload_pointer_icons();
            }
            LongPressTimeout => {
                // Original first refreshes Dispatcher key-gesture timeouts, even if the
                // subsequent Settings/DeviceConfig read fails.
                self.native.notify_key_gesture_timeouts_changed();
                let timeout = settings
                    .secure_int_for_current_user(setting.name(), 400)
                    .map_err(|error| error.to_string())?;
                let source = self
                    .deep_press_enabled
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone()
                    .ok_or(
                        "Input DeviceConfig input_native_boot/deep_press_enabled source is absent",
                    )?;
                let feature_enabled = source()?;
                let enabled = feature_enabled && timeout <= 400;
                native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("{} motion classifier because {reason}: feature {}, long press timeout = {timeout}",
                        if enabled { "Enabling" } else { "Disabling" },
                        if feature_enabled { "enabled" } else { "disabled" }));
                self.native.set_motion_classifier_enabled(enabled);
            }
            MaximumObscuringOpacityForTouch => {
                let opacity = settings
                    .maximum_obscuring_opacity_for_touch()
                    .map_err(|error| error.to_string())?;
                if opacity < 0.0 || opacity > 1.0 {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                        &format!("Invalid maximum obscuring opacity {opacity}, it should be >= 0 and <= 1, rejecting update."));
                    return Ok(());
                }
                self.native.set_maximum_obscuring_opacity_for_touch(opacity);
            }
            ShowKeyPresses => {
                let enabled = read_system(0)? != 0;
                let service = self.service.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                    .ok_or("InputSettingsObserver has no retained InputManagerService")?;
                service.update_focus_event_debug_view_enabled(enabled)?;
            }
        }
        Ok(())
    }
}
