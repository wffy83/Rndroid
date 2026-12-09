// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/power/AttentionDetector.java
// Copyright (C) 2019 The Android Open Source Project

//! AttentionDetector construction/configuration and activity/wakefulness bookkeeping.
//! Actual attention requests/callbacks/cancellation remain unimplemented; activity bookkeeping
//! with no outstanding request is not evidence for the complete attention/timeout lifecycle.
use crate::native_power::{PowerError, UserActivityEvent, Wakefulness};
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverChange,
    ContentObserverRegistration, NativeContentObserverTransport};
use native_framework::native_content_settings_client::NativePowerSettingsClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_read::{DeviceConfigInterface};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_framework::native_local_services::LocalService;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering}};

const TAG: &str = "AttentionDetector";
const NAMESPACE: &str = "attention_manager_service";
const MAX: &str = "max_extension_millis";
const PRE: &str = "pre_dim_check_duration_millis";
const POST: &str = "post_dim_check_duration_millis";
extern "C" { fn native_power_attention_extension_stats(previous: i64); }

#[derive(Default)]
struct References {
    context: Option<NativeApplicationContext>,
    settings: Option<NativePowerSettingsClient>,
    config: Option<SystemServerDeviceConfig>,
    _attention_manager: Option<LocalService>,
    _window_manager: Option<Arc<crate::window_manager::window_manager_local_service::WindowManagerInternal>>,
    observer: Option<ContentObserverRegistration>,
}

pub(in crate::native_power) struct AttentionDetector {
    // The same PMS mLock is retained for the later attention-result callback; systemReady
    // itself does not add a detector lock around Settings/LocalServices/Binder operations.
    _power_lock: Arc<Monitor>,
    references: Mutex<References>,
    enabled: AtomicBool,
    default_maximum: AtomicI64,
    maximum: AtomicI64,
    pre_dim: AtomicI64,
    requested_post_dim: AtomicI64,
    requested: AtomicBool,
    last_acted_on_next_screen_dimming: AtomicI64,
    last_user_activity_time: AtomicI64,
    consecutive_extensions: AtomicI64,
    wakefulness: AtomicI32,
}
impl AttentionDetector {
    pub(in crate::native_power) fn new(power_lock: Arc<Monitor>) -> Arc<Self> {
        Arc::new(Self { _power_lock: power_lock, references: Mutex::new(References::default()),
            enabled: AtomicBool::new(false), default_maximum: AtomicI64::new(0),
            maximum: AtomicI64::new(0), pre_dim: AtomicI64::new(0), requested_post_dim: AtomicI64::new(0),
            requested: AtomicBool::new(false), last_acted_on_next_screen_dimming: AtomicI64::new(0),
            last_user_activity_time: AtomicI64::new(0),
            consecutive_extensions: AtomicI64::new(0), wakefulness: AtomicI32::new(Wakefulness::Awake as i32) })
    }
    pub(in crate::native_power) fn update_user_activity(&self, next_screen_dimming: i64, _dim_duration: i64)
        -> Result<i64, PowerError> {
        // Original short-circuit order. A missing optional AttentionManager means unsupported,
        // not a startup dependency; an enabled, present owner must perform its real query.
        if next_screen_dimming == self.last_acted_on_next_screen_dimming.load(Ordering::SeqCst)
            || !self.enabled.load(Ordering::SeqCst)
            || self.references()._attention_manager.is_none() {
            return Ok(next_screen_dimming);
        }
        Err(PowerError::NotReady("AttentionManager support query/WindowManager keyguard/attention request callbacks"))
    }
    pub(in crate::native_power) fn on_user_activity(&self, time: i64, event: UserActivityEvent) -> Result<i32, PowerError> {
        match event {
            UserActivityEvent::Attention => {
                self.consecutive_extensions.fetch_add(1, Ordering::SeqCst);
                Ok(0)
            }
            UserActivityEvent::Other | UserActivityEvent::Button | UserActivityEvent::Touch
                | UserActivityEvent::Accessibility => {
                self.cancel_current_request_if_any()?;
                self.last_user_activity_time.store(time, Ordering::SeqCst);
                self.reset_consecutive_extensions();
                Ok(1)
            }
            _ => Ok(-1),
        }
    }
    pub(in crate::native_power) fn on_wakefulness_change_started(&self, wakefulness: Wakefulness) -> Result<(), PowerError> {
        self.wakefulness.store(wakefulness as i32, Ordering::SeqCst);
        if wakefulness != Wakefulness::Awake {
            self.cancel_current_request_if_any()?;
            self.reset_consecutive_extensions();
        }
        Ok(())
    }
    fn cancel_current_request_if_any(&self) -> Result<(), PowerError> {
        if self.requested.load(Ordering::SeqCst) {
            // checkAttention and its callback/cancel LocalService contract are not yet paired.
            // Never clear a live request without calling its original owner.
            return Err(PowerError::NotReady("AttentionManager.cancelAttentionCheck"));
        }
        Ok(())
    }
    fn reset_consecutive_extensions(&self) {
        let previous = self.consecutive_extensions.swap(0, Ordering::SeqCst);
        if previous > 0 { unsafe { native_power_attention_extension_stats(previous) }; }
    }
    fn references(&self) -> std::sync::MutexGuard<'_, References> {
        self.references.lock().unwrap_or_else(|error| error.into_inner())
    }
    fn update_enabled(&self) -> Result<(), native_framework::native_content_runtime::ContentError> {
        let settings = self.references().settings.clone().expect("systemReady stores Context before observers");
        let enabled = settings.adaptive_sleep_enabled()?;
        self.enabled.store(enabled, Ordering::SeqCst);
        Ok(())
    }
    pub(in crate::native_power) fn system_ready(self: &Arc<Self>, context: NativeApplicationContext,
        settings: NativePowerSettingsClient, config: SystemServerDeviceConfig,
        main_handler: &Handler) -> Result<(), PowerError> {
        {
            let mut references = self.references();
            references.context = Some(context.clone());
            references.settings = Some(settings.clone());
        }
        self.update_enabled().map_err(PowerError::Settings)?;
        self.references()._attention_manager = LocalService::get("android.attention.AttentionManagerInternal");
        self.references()._window_manager = crate::window_manager::window_manager_local_service::WindowManagerInternal::get();
        self.default_maximum.store(i64::from(context.context_integer(
            crate::native_power::constructor_resources::r::CONFIG_ATTENTIONMAXIMUMEXTENSION)
            .map_err(PowerError::Environment)?), Ordering::SeqCst);

        let observer = native_framework::native_activity_manager_framework_client::user_switch::synchronous_observer(
            Arc::new(UserSwitch(self.clone())));
        match native_framework::native_activity_manager_framework_client::register_user_switch_observer(
            Some(&observer.as_binder()), Some(TAG)) {
            Ok(()) => {},
            Err(error) if error.is_remote_transport_failure() => {}, // Original catch RemoteException only.
            Err(error) => return Err(PowerError::Context(error)),
        }

        // new Handler(context.getMainLooper()), not ActivityThread.H and not an async Handler.
        let executor = HandlerExecutor::new(&main_handler.create_handler(false, false));
        let owner = self.clone();
        let observer = NativeContentObserverTransport::new(allocate_content_observer_id(), None,
            Arc::new(move |change: ContentObserverChange| {
                let owner = owner.clone();
                // ContentObserver ignores Handler.post's false return after Looper quit.
                // This unshared, queued Handler has no null-token or inline-dispatch failure.
                let _ = executor.execute_fallible(move || {
                    for _uri in change.uris { owner.update_enabled().map_err(CallbackFailure::new)?; }
                    Ok(())
                });
            })).map_err(PowerError::Settings)?;
        let content = native_framework::native_content_adapter::framework_content_service().map_err(PowerError::Context)?;
        let registration = settings.register_adaptive_sleep_observer(content, observer,
            context.application_target_sdk().map_err(PowerError::Environment)?).map_err(PowerError::Settings)?;
        self.references().observer = registration;
        self.references().config = Some(config.clone());
        self.read_values()?;
        let owner = self.clone();
        config.register_handler_namespace_listener(NAMESPACE, HandlerExecutor::new(main_handler),
            Arc::new(move |properties| {
                for key in properties.properties.keys() {
                    if matches!(key.as_str(), MAX | PRE | POST) {
                        return owner.read_values().map_err(CallbackFailure::new);
                    }
                    native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG, &format!("Ignoring change on {key}"));
                }
                Ok(())
            })).map_err(PowerError::Context)?;
        Ok(())
    }
    fn read_values(&self) -> Result<(), PowerError> {
        let config = self.references().config.clone().expect("systemReady assigns DeviceConfig before reads");
        let maximum = self.value(&config, MAX, self.default_maximum.load(Ordering::SeqCst), 3_600_000)?;
        self.maximum.store(maximum, Ordering::SeqCst);
        let pre = self.value(&config, PRE, 2_000, 13_000)?;
        self.pre_dim.store(pre, Ordering::SeqCst);
        let post = self.value(&config, POST, 0, 10_000)?;
        self.requested_post_dim.store(post, Ordering::SeqCst);
        native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG, &format!(
            "readValuesFromDeviceConfig():\nmMaximumExtensionMillis={maximum}\nmPreDimCheckDurationMillis={pre}\nmRequestedPostDimTimeoutMillis={post}"));
        Ok(())
    }
    fn value(&self, config: &SystemServerDeviceConfig, key: &str, default: i64, maximum: i64) -> Result<i64, PowerError> {
        let value = config.get_long(NAMESPACE, key, default).map_err(PowerError::Context)?;
        if value < 0 || value > maximum {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, TAG, &format!("Bad flag value supplied for: {key}"));
            Ok(default)
        } else { Ok(value) }
    }
}
struct UserSwitch(Arc<AttentionDetector>);
impl native_framework::native_activity_manager_framework_client::user_switch::SynchronousUserSwitchCallbacks for UserSwitch {
    fn on_user_switching(&self, _new_user: i32) -> binder::Result<()> {
        // Deliberately read USER_CURRENT again, not the callback's newUserId.
        self.0.update_enabled().map_err(native_framework::native_content_runtime::binder_error::content_status)
    }
}
