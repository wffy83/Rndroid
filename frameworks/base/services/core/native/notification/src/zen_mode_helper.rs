// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/ZenModeHelper.java
// Copyright (c) 2014, The Android Open Source Project

//! ZenModeHelper's resource configuration input. This is not a replacement constructor:
//! active configs, SettingsObserver, providers and callback effects must still be attached.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAppOpsManager,
    NativeContextNotificationManager};
use native_framework::native_handler_runtime::{elapsed_realtime_millis, CallbackFailure, Handler, HandlerError,
    Looper, MessageOptions, TypedEventDispatcher, TypedHandler};
use crate::native_condition_providers::ServiceState as ConditionProviders;
use crate::native_zen_mode_filtering::{FilteringRecord, ZenModeFiltering};
use crate::native_zen_mode_event_logger::ZenModeEventLogger;
use crate::native_zen_mode_event_logger::ZenModeInfo;
use crate::native_zen_log::{trace_config, trace_set_consolidated_zen_policy, trace_set_zen_mode};
use native_framework::SystemUiFlagResolver;
use native_framework::native_system_resources_client::{ResourceReadError, XmlResourceAttribute, XmlResourceParser};
use native_framework::native_xml::{DoubleAttributeError, Event, IntAttributeError, PullReader, TypedElement};
use native_framework::native_zen_mode_config::config::{ConfigReadError, ZenModeConfig};
use native_framework::native_zen_mode_config::rule::ZenRule;
use native_framework::native_notification_policy::Policy;
use native_framework::native_zen_policy::{Category, ZenPolicy};
use android_binary_xml::AttributeValue;
use std::io;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use parking_lot::ReentrantMutex;
use once_cell::sync::OnceCell;

// Original class-static DEBUG, initialized before the constructor's observable work.
static DEBUG: once_cell::sync::Lazy<bool> = once_cell::sync::Lazy::new(||
    native_framework::native_log_output::is_loggable("ZenModeHelper", 3));

#[path = "zen_mode_conditions.rs"]
mod zen_mode_conditions;
#[path = "zen_settings_observer.rs"]
mod zen_settings_observer;
pub use zen_mode_conditions::ProviderConstructors;

// Java synchronizes on each ZenModeConfig object, not on ZenModeHelper. mConfigs and mConfig
// can refer to this same allocation while setConfigLocked switches mConfig under the *old*
// object's monitor. The data mutex is never held across provider Binder or callback calls.
struct ConfigEntry {
    monitor: ReentrantMutex<()>,
    data: Mutex<ZenModeConfig>,
}

/// The one original ZenModeHelper, retained by NMS; config objects in `mConfigs` and
/// `mConfig` share allocations, while `mDefaultConfig.copy()` owns distinct ZenRule objects.
/// No Binder or Settings observer is published until the original constructor finishes.
pub struct ZenModeHelper {
    context: NativeApplicationContext,
    settings: NativeSettingsIntClient,
    handler: Handler,
    appops: Option<NativeContextAppOpsManager>,
    _notification_manager: Option<NativeContextNotificationManager>,
    default_config: ZenModeConfig,
    active_config: Mutex<Arc<ConfigEntry>>,
    configs_lock: ReentrantMutex<()>,
    configs: Mutex<Vec<(i32, Arc<ConfigEntry>)>>,
    consolidated_policy: Mutex<Policy>,
    zen_mode: AtomicI32,
    user: AtomicI32,
    suppressed_effects: AtomicI64,
    boot_complete: AtomicBool,
    audio_manager_internal: Mutex<Option<native_framework::native_local_services::LocalService>>,
    package_manager: Mutex<Option<native_framework::native_context_impl::NativeContextPackageManager>>,
    rules_uid_cache: Mutex<Vec<(String, i32)>>,
    priority_exempt_packages: Mutex<Option<Vec<Option<String>>>>,
    settings_observer: OnceCell<Arc<zen_settings_observer::ZenSettingsObserver>>,
    filtering: OnceCell<Arc<ZenModeFiltering>>,
    conditions: OnceCell<Arc<zen_mode_conditions::ZenModeConditions>>,
    flag_resolver: SystemUiFlagResolver,
    event_logger: Mutex<ZenModeEventLogger>,
    callbacks: Mutex<Vec<Arc<dyn ZenCallback>>>,
    messages: OnceCell<TypedHandler<ZenMessage>>,
}

/// ZenModeHelper.Callback's original five hooks. The Metrics callback occupies index zero;
/// NMS adds its callback after the helper constructor and before PreferencesHelper creation.
pub trait ZenCallback: Send + Sync {
    /// Configuration object changed.
    fn on_config_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Effective Zen mode changed; H invokes this after its MSG_DISPATCH dequeue.
    fn on_zen_mode_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// User-facing policy changed.
    fn on_policy_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Consolidated policy changed.
    fn on_consolidated_policy_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Automatic rule status changed for its original user, package and id.
    fn on_automatic_rule_status_changed(&self, _user: i32, _package: &str,
        _id: &str, _status: i32) -> Result<(), CallbackFailure> { Ok(()) }
}

enum ZenMessage { DispatchZenChanged, Metrics, RingerAudio(bool) }
struct ZenDispatch(Weak<ZenModeHelper>);
impl TypedEventDispatcher<ZenMessage> for ZenDispatch {
    fn dispatch(&self, message: ZenMessage) {
        self.try_dispatch(message).expect("ZenModeHelper H direct dispatch failed");
    }
    fn try_dispatch(&self, message: ZenMessage) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                "ZenModeHelper released before H dispatch")))?;
        match message {
            ZenMessage::DispatchZenChanged => owner.dispatch_zen_mode_changed(),
            ZenMessage::Metrics => owner.emit_metrics(),
            ZenMessage::RingerAudio(apply_to_ringer) => owner.update_ringer_and_audio(apply_to_ringer),
        }
    }
}

struct MetricsState {
    previous_zen: i32, mode_time_ms: i64,
    previous_rule_count: i32, rule_time_ms: i64,
    previous_type: i32, type_time_ms: i64,
}
struct ZenMetrics { owner: Weak<ZenModeHelper>, state: Mutex<MetricsState> }
impl ZenCallback for ZenMetrics {
    fn on_config_changed(&self) -> Result<(), CallbackFailure> { self.emit() }
    fn on_zen_mode_changed(&self) -> Result<(), CallbackFailure> { self.emit() }
}
impl ZenMetrics {
    fn emit(&self) -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                "Zen Metrics callback outlived helper")))?;
        owner.post_metrics_timer()?;
        let zen = owner.zen_mode();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = elapsed_realtime_millis() as i64;
        let since_mode = now.wrapping_sub(state.mode_time_ms);
        if state.previous_zen != zen || since_mode > 60_000 {
            if state.previous_zen != -1 {
                native_framework::native_metrics_logger_client::MetricsLogger::count(
                    &format!("dnd_mode_{}", state.previous_zen), since_mode as i32)
                    .map_err(CallbackFailure::new)?;
            }
            state.previous_zen = zen;
            state.mode_time_ms = now;
        }
        let now = elapsed_realtime_millis() as i64;
        let since_rules = now.wrapping_sub(state.rule_time_ms);
        {
            let active = owner.active_entry();
            let _monitor = active.monitor.lock();
            let rule_count = active.data.lock().unwrap_or_else(|e| e.into_inner())
                .automatic_rules().count() as i32;
            if state.previous_rule_count != rule_count || since_rules > 60_000 {
                if state.previous_rule_count != -1 {
                    native_framework::native_metrics_logger_client::MetricsLogger::count("dnd_rule_count",
                        rule_count.wrapping_sub(state.previous_rule_count))
                        .map_err(CallbackFailure::new)?;
                }
                state.previous_rule_count = rule_count;
                // Preserve the original Metrics.emitRules assignment (elapsed interval, not
                // absolute timestamp); changing this changes every later emission gate.
                state.rule_time_ms = since_rules;
            }
        }
        let now = elapsed_realtime_millis() as i64;
        let since_type = now.wrapping_sub(state.type_time_ms);
        {
            let active = owner.active_entry();
            let _monitor = active.monitor.lock();
            let config = active.data.lock().unwrap_or_else(|e| e.into_inner());
            let zen_type = if owner.zen_mode() == 0 { 0 }
                else if config.manual_rule.is_some() { 1 } else { 2 };
            if state.previous_type != zen_type || since_type > 60_000 {
                if state.previous_type != -1 {
                    native_framework::native_metrics_logger_client::MetricsLogger::count(
                        &format!("dnd_type_{}", state.previous_type), since_type as i32)
                        .map_err(CallbackFailure::new)?;
                }
                state.previous_type = zen_type;
                state.type_time_ms = now;
            }
        }
        Ok(())
    }
}

impl ZenModeHelper {
    /// Original constructor order through active config, SettingsObserver, Filtering and
    /// conditional system providers. `handler` is a distinct synchronous H on the same main
    /// Looper that NMS's WorkerHandler uses, not a replacement thread or copied queue.
    pub fn construct(context: NativeApplicationContext, settings: NativeSettingsIntClient,
        condition_providers: Arc<ConditionProviders>, constructors: &dyn ProviderConstructors,
        flag_resolver: SystemUiFlagResolver, event_logger: ZenModeEventLogger)
        -> Result<Arc<Self>, CallbackFailure> {
        let _debug = *DEBUG;
        let main = Looper::main_handler().ok_or_else(|| CallbackFailure::new(
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("ZenModeHelper requires NMS main Looper"))))?;
        let handler = main.create_handler(false, false);
        // addCallback(mMetrics) belongs immediately after H construction. Metrics' first
        // observable emit occurs only after a later config/zen callback, never in this prefix.
        let appops = context.appops_manager().map_err(CallbackFailure::new)?;
        let notification_manager = context.notification_manager().map_err(CallbackFailure::new)?;
        let mut default_config = read_default_config(&context).map_err(CallbackFailure::new)?;
        update_default_automatic_rule_names(&mut default_config, &context)
            .map_err(CallbackFailure::new)?;
        let active = ConfigEntry::new(default_config.clone());
        let initial_policy = active.data.lock().unwrap_or_else(|e| e.into_inner())
            .to_notification_policy();
        let owner = Arc::new(Self { context: context.clone(), settings: settings.clone(),
            handler, appops, _notification_manager: notification_manager, default_config,
            active_config: Mutex::new(active.clone()), configs_lock: ReentrantMutex::new(()),
            configs: Mutex::new(vec![(0, active)]), consolidated_policy: Mutex::new(initial_policy),
            zen_mode: AtomicI32::new(0), user: AtomicI32::new(0),
            suppressed_effects: AtomicI64::new(0), boot_complete: AtomicBool::new(false),
            audio_manager_internal: Mutex::new(None), package_manager: Mutex::new(None),
            rules_uid_cache: Mutex::new(Vec::new()),
            priority_exempt_packages: Mutex::new(None),
            settings_observer: OnceCell::new(), filtering: OnceCell::new(),
            conditions: OnceCell::new(), flag_resolver, event_logger: Mutex::new(event_logger),
            callbacks: Mutex::new(Vec::new()), messages: OnceCell::new() });
        let metrics: Arc<dyn ZenCallback> = Arc::new(ZenMetrics {
            owner: Arc::downgrade(&owner), state: Mutex::new(MetricsState {
                previous_zen: -1, mode_time_ms: 0, previous_rule_count: -1, rule_time_ms: 0,
                previous_type: -1, type_time_ms: 0,
            }),
        });
        owner.callbacks.lock().unwrap_or_else(|e| e.into_inner()).push(metrics);
        owner.messages.set(owner.handler.typed(Arc::new(ZenDispatch(Arc::downgrade(&owner)))))
            .map_err(|_| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::AlreadyExists,
                "Zen H already assigned")))?;
        let setting_effect: Arc<dyn zen_settings_observer::ZenSettingEffect> = owner.clone();
        let observer = zen_settings_observer::ZenSettingsObserver::new(context.clone(),
            settings.zen_mode_observer(), &owner.handler, Arc::downgrade(&setting_effect))?;
        observer.observe()?; // original register then update(null), before Filtering
        owner.settings_observer.set(observer).map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::AlreadyExists,
                "Zen SettingsObserver already assigned")))?;
        let filtering = ZenModeFiltering::new(context.clone(), settings.notification_messaging())
            .map_err(|error| error.into_callback_failure())?;
        owner.filtering.set(filtering).map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::AlreadyExists,
                "ZenModeFiltering already assigned")))?;
        let callbacks: Arc<dyn zen_mode_conditions::ZenOwnerCallbacks> = owner.clone();
        let conditions = zen_mode_conditions::ZenModeConditions::new(condition_providers,
            Arc::downgrade(&callbacks), constructors)?;
        owner.conditions.set(conditions).map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::AlreadyExists,
                "ZenModeConditions already assigned")))?;
        Ok(owner)
    }

    /// The active policy value read by PreferencesHelper at its original constructor point.
    pub fn consolidated_policy(&self) -> Policy {
        self.consolidated_policy.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Original `getNotificationPolicy()` over mConfig, distinct from mConsolidatedPolicy.
    pub fn notification_policy(&self) -> Policy {
        let active = self.active_entry();
        let policy = active.data.lock().unwrap_or_else(|e| e.into_inner())
            .to_notification_policy();
        policy
    }

    /// The current live Zen mode, not a guess from the default or restored XML version.
    pub fn zen_mode(&self) -> i32 { self.zen_mode.load(Ordering::Relaxed) }

    /// Original getConfig returns an independent snapshot under mConfig's monitor.
    pub fn zen_mode_config(&self) -> ZenModeConfig {
        let active = self.active_entry();
        let _monitor = active.monitor.lock();
        let mut snapshot = active.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        snapshot.version = 0; // getConfig copies through Parcel, which omits the XML version.
        snapshot
    }

    /// ZenModeExtractor invokes the original helper under the live mConfig object's monitor.
    /// Filtering reads the current mode/policy lazily, so an OFF mode still returns before any
    /// Record getter; this is not a cached Settings value or a skipped extractor.
    pub fn should_intercept(&self, record: &dyn FilteringRecord)
        -> Result<bool, CallbackFailure> {
        let config = self.active_entry();
        let _monitor = config.monitor.lock();
        let filtering = self.filtering.get().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::NotConnected,
                "ZenModeFiltering not constructed")))?;
        let mode = self.zen_mode();
        let policy = self.consolidated_policy();
        filtering.should_intercept(mode, &policy, record)
            .map_err(crate::native_zen_mode_filtering::FilteringError::into_callback_failure)
    }

    /// Cancellation's recordCallerLocked uses this same filtering instance independently of
    /// the current Zen mode; mode zero is not a shortcut around Telecom/category reads.
    pub fn is_call(&self, record: &dyn FilteringRecord) -> Result<bool, CallbackFailure> {
        self.filtering.get().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::NotConnected, "ZenModeFiltering not constructed")))?
            .is_call(record)
            .map_err(crate::native_zen_mode_filtering::FilteringError::into_callback_failure)
    }

    /// `NotificationManager.zenModeToInterruptionFilter` at NMS callback and init reads.
    pub fn listener_interruption_filter(&self) -> i32 {
        match self.zen_mode() { 0 => 1, 1 => 2, 2 => 3, 3 => 4, _ => 0 }
    }

    /// Original addCallback, called by NMS immediately after helper construction.
    pub fn add_callback(&self, callback: Arc<dyn ZenCallback>) {
        self.callbacks.lock().unwrap_or_else(|e| e.into_inner()).push(callback);
    }

    fn post_metrics_timer(&self) -> Result<(), CallbackFailure> {
        let messages = self.messages.get().expect("Zen H installed before callbacks");
        messages.handler().remove_messages(2);
        match messages.send_delayed(ZenMessage::Metrics, 6 * 60 * 60 * 1000,
            MessageOptions { what: 2, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn dispatch_zen_mode_changed(&self) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let callback = self.callbacks.lock().unwrap_or_else(|e| e.into_inner())
                .get(index).cloned();
            let Some(callback) = callback else { return Ok(()); };
            callback.on_zen_mode_changed()?;
            index += 1;
        }
    }

    fn emit_metrics(&self) -> Result<(), CallbackFailure> {
        let callback = self.callbacks.lock().unwrap_or_else(|e| e.into_inner())
            .first().cloned().expect("Zen Metrics callback installed");
        callback.on_zen_mode_changed()
    }

    fn dispatch_callbacks(&self,
        invoke: impl Fn(&dyn ZenCallback) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        // Java's ArrayList iteration observes a callback appended by an earlier callback.
        let mut index = 0;
        loop {
            let callback = self.callbacks.lock().unwrap_or_else(|e| e.into_inner())
                .get(index).cloned();
            let Some(callback) = callback else { return Ok(()); };
            invoke(callback.as_ref())?;
            index += 1;
        }
    }

    fn active_entry(&self) -> Arc<ConfigEntry> {
        self.active_config.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn store_config(&self, user: i32, config: Arc<ConfigEntry>) {
        let _monitor = self.configs_lock.lock();
        let mut configs = self.configs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, old)) = configs.iter_mut().find(|(existing, _)| *existing == user) {
            *old = config;
        } else {
            let index = configs.iter().position(|(existing, _)| *existing > user)
                .unwrap_or(configs.len());
            configs.insert(index, (user, config));
        }
    }

    /// Original `setConfigLocked` entry for the ordinary XML load. The previous active
    /// config's monitor is retained across both condition passes, callbacks and Settings.
    pub fn set_config(&self, config: ZenModeConfig, reason: &str,
        trigger: Option<&native_framework::native_intent::Utf16ComponentName>, calling_uid: i32,
        from_system_or_system_ui: bool) -> Result<bool, CallbackFailure> {
        let old = self.active_entry();
        let _monitor = old.monitor.lock();
        self.set_config_locked(ConfigEntry::new(config), reason, trigger, true,
            calling_uid, from_system_or_system_ui)
    }

    fn set_config_locked(&self, config: Arc<ConfigEntry>, reason: &str,
        trigger: Option<&native_framework::native_intent::Utf16ComponentName>, set_ringer_mode: bool,
        calling_uid: i32, from_system_or_system_ui: bool)
        -> Result<bool, CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let (valid, user) = {
            let data = config.data.lock().unwrap_or_else(|e| e.into_inner());
            (data.is_valid(), data.user)
        };
        if !valid {
            // The original warning includes ZenModeConfig.toString; that owner formatter is
            // paired with ZenLog below, before this path is made publishable.
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ZenModeHelper",
                "Invalid config in setConfigLocked");
            return Ok(false);
        }
        if user != self.user.load(Ordering::Relaxed) {
            self.store_config(user, config);
            return Ok(true);
        }
        let conditions = self.conditions.get().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::NotConnected,
                "ZenModeConditions not constructed before setConfigLocked")))?;
        conditions.evaluate_config(&config, None, false)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        self.store_config(user, config.clone());
        let old = self.active_entry();
        let old_value = old.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let new_value = config.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        trace_config(reason, Some(&old_value), Some(&new_value))
            .map_err(CallbackFailure::new)?;
        if old_value.to_notification_policy() != new_value.to_notification_policy() {
            self.dispatch_callbacks(|callback| callback.on_policy_changed())?;
        }
        self.update_config_and_zen_mode(config.clone(), reason, set_ringer_mode,
            calling_uid, from_system_or_system_ui)?;
        conditions.evaluate_config(&config, trigger, true)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        Ok(true)
    }

    fn update_config_and_zen_mode(&self, config: Arc<ConfigEntry>, reason: &str,
        set_ringer_mode: bool, calling_uid: i32, from_system_or_system_ui: bool)
        -> Result<(), CallbackFailure> {
        // Flag selection is intentionally the first observable operation in this method.
        let log_events = self.flag_resolver.log_dnd_state_events_enabled()
            .map_err(CallbackFailure::new)?;
        let old = self.active_entry();
        let old_value = old.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let old_policy = self.consolidated_policy();
        let previous = ZenModeInfo::new(self.zen_mode(), Some(&old_value), Some(&old_policy));
        let new_value = config.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if old_value != new_value {
            *self.active_config.lock().unwrap_or_else(|e| e.into_inner()) = config;
            self.dispatch_callbacks(|callback| callback.on_config_changed())?;
            self.update_consolidated_policy(reason)?;
        }
        write_config_etag(&self.settings, &new_value)?;
        self.evaluate_zen_mode(reason, set_ringer_mode)?;
        if log_events {
            let active = self.active_entry();
            let value = active.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let policy = self.consolidated_policy();
            let new = ZenModeInfo::new(self.zen_mode(), Some(&value), Some(&policy));
            self.event_logger.lock().unwrap_or_else(|e| e.into_inner())
                .maybe_log_zen_change(previous, new, calling_uid, from_system_or_system_ui)
                .map_err(CallbackFailure::new)?;
        }
        Ok(())
    }

    fn evaluate_zen_mode(&self, reason: &str, set_ringer_mode: bool)
        -> Result<(), CallbackFailure> {
        let before_policy_hash = self.consolidated_policy().java_hash_code();
        let before = self.zen_mode();
        let active = self.active_entry();
        let _monitor = active.monitor.lock();
        let config = active.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let zen = compute_zen_mode(&self.settings, &config, self.context.user_id() as i32)?;
        trace_set_zen_mode(zen, reason).map_err(CallbackFailure::new)?;
        self.zen_mode.store(zen, Ordering::Relaxed);
        self.set_zen_mode_setting_and_upgrade(zen)?;
        self.update_consolidated_policy(reason)?;
        let after_policy_hash = self.consolidated_policy().java_hash_code();
        let apply_ringer = should_apply_to_ringer(set_ringer_mode, zen, before,
            before_policy_hash, after_policy_hash);
        let messages = self.messages.get().expect("Zen H installed before config effects");
        messages.handler().remove_messages(5);
        match messages.send(ZenMessage::RingerAudio(apply_ringer),
            MessageOptions { what: 5, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {},
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        if zen != before {
            messages.handler().remove_messages(1);
            match messages.send(ZenMessage::DispatchZenChanged,
                MessageOptions { what: 1, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => {},
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    fn update_consolidated_policy(&self, reason: &str) -> Result<(), CallbackFailure> {
        let active = self.active_entry();
        let _monitor = active.monitor.lock();
        let config = active.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let updated = consolidated_policy(&config);
        if self.consolidated_policy() != updated {
            *self.consolidated_policy.lock().unwrap_or_else(|e| e.into_inner()) = updated.clone();
            self.dispatch_callbacks(|callback| callback.on_consolidated_policy_changed())?;
            trace_set_consolidated_zen_policy(&updated, reason)
                .map_err(CallbackFailure::new)?;
        }
        Ok(())
    }

    /// `initZenMode` runs only after NMS.loadPolicyFile, including its default-file branch.
    pub fn init_zen_mode(&self) -> Result<(), CallbackFailure> {
        let active = self.active_entry();
        let _monitor = active.monitor.lock();
        self.update_config_and_zen_mode(active.clone(), "init", true, 1000, true)
    }

    /// `setNotificationPolicy` copies the active configuration under its monitor, applies
    /// Policy fields at the config owner, then enters the ordinary setConfigLocked path.
    pub fn set_notification_policy(&self, policy: &Policy, calling_uid: i32,
        from_system_or_system_ui: bool) -> Result<(), CallbackFailure> {
        let active = self.active_entry();
        let _monitor = active.monitor.lock();
        let mut next = active.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        next.apply_notification_policy(Some(policy));
        let _ = self.set_config_locked(ConfigEntry::new(next), "setNotificationPolicy", None,
            true, calling_uid, from_system_or_system_ui)?;
        Ok(())
    }

    /// Ordinary NMS policy XML's `<zen>` section. The parsed config is committed through the
    /// same active-config, condition and Settings path as an in-process setConfig call.
    pub fn read_policy_xml<R: PullReader>(&self, root: &R::Element, reader: &mut R)
        -> Result<(), ReadPolicyError> {
        read_existing_policy_xml(root, reader, &self.settings, &self.default_config,
            |config, reason| self.set_config(config, reason, None, 1000, true))
    }

    /// Original `writeXml(out,false,null,USER_ALL)` under mConfigsLock, preserving the
    /// SparseArray's ascending user order and each live config's rule references.
    pub fn write_policy_xml(&self, out: &mut native_framework::native_xml::serializer::ResolvedSerializer<'_>)
        -> Result<(), native_framework::native_zen_mode_config::PolicyWriteError> {
        let _monitor = self.configs_lock.lock();
        let configs = self.configs.lock().unwrap_or_else(|e| e.into_inner());
        for (_, entry) in configs.iter() {
            entry.data.lock().unwrap_or_else(|e| e.into_inner()).write_xml(out, None)?;
        }
        Ok(())
    }

    /// NMS loads this framework string-array after initZenMode and before the main Handler can
    /// process posted MSG_RINGER_AUDIO. A null array is distinct from an empty one in AppOps.
    pub fn set_priority_exempt_packages(&self, packages: Vec<Option<String>>) {
        *self.priority_exempt_packages.lock().unwrap_or_else(|e| e.into_inner()) = Some(packages);
    }

    fn update_ringer_and_audio(&self, should_apply_to_ringer: bool)
        -> Result<(), CallbackFailure> {
        // Retain the actual LocalServices result. Its absent Native producer is an explicit
        // Audio startup boundary, not evidence that original Android permits omission.
        if self.audio_manager_internal.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Zen AudioManagerInternal delegate/ringer owner is not paired")));
        }
        let _ = should_apply_to_ringer; // applyZenToRingerMode returns at original null gate.
        self.apply_restrictions()
    }

    fn apply_restrictions(&self) -> Result<(), CallbackFailure> {
        use native_framework::native_notification_policy::{ALARMS, CALLS, MEDIA, REPEAT_CALLERS, SYSTEM};
        const OP_VIBRATE: i32 = 3;
        const OP_PLAY_AUDIO: i32 = 28;
        const MODE_ALLOWED: i32 = 0;
        const MODE_IGNORED: i32 = 1;
        let appops = self.appops.as_ref().ok_or_else(|| CallbackFailure::new(
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("ZenModeHelper.mAppOps"))))?;
        let zen = self.zen_mode();
        let policy = self.consolidated_policy();
        let suppressed = self.suppressed_effects.load(Ordering::Relaxed);
        let priority = zen == 1;
        let alarms_only = zen == 3;
        let silence = zen == 2;
        let allow_calls = policy.priority_categories & CALLS != 0;
        let allow_repeat = policy.priority_categories & REPEAT_CALLERS != 0;
        let mute_notifications = zen != 0 || suppressed & 1 != 0;
        let mute_calls = alarms_only || priority && !(allow_calls || allow_repeat)
            || suppressed & 2 != 0;
        let mute_alarms = priority && policy.priority_categories & ALARMS == 0;
        let mute_media = priority && policy.priority_categories & MEDIA == 0;
        let mute_system = alarms_only || priority && policy.priority_categories & SYSTEM == 0;
        let mute_everything = silence || priority
            && ZenModeConfig::are_all_zen_behavior_sounds_muted(&policy);
        let exceptions = if priority {
            self.priority_exempt_packages.lock().unwrap_or_else(|e| e.into_inner()).clone()
        } else { None };
        for &usage in native_framework::native_audio_attributes::sdk_usages() {
            let behavior = native_framework::native_audio_attributes::suppressible_usage(usage);
            let mute = match behavior {
                3 => false,
                1 => mute_notifications || mute_everything,
                2 => mute_calls || mute_everything,
                4 => mute_alarms || mute_everything,
                5 => mute_media || mute_everything,
                6 => mute_system || mute_everything,
                _ => mute_everything,
            };
            let exception_slice = exceptions.as_deref();
            let restrict = |code: i32, mute: bool| -> Result<(), CallbackFailure> {
                let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
                appops.set_restriction(code, usage,
                    if mute { MODE_IGNORED } else { MODE_ALLOWED }, exception_slice)
                    .map_err(CallbackFailure::new)
            };
            if behavior == 6 && usage == 13 {
                restrict(OP_PLAY_AUDIO, mute)?;
                restrict(OP_VIBRATE, false)?;
            } else {
                restrict(OP_VIBRATE, mute)?;
                restrict(OP_PLAY_AUDIO, mute)?;
            }
        }
        Ok(())
    }

    fn set_zen_mode_setting_and_upgrade(&self, zen: i32) -> Result<(), CallbackFailure> {
        write_zen_mode_setting(&self.settings, zen)?;
        self.show_zen_upgrade_notification(zen)
    }

    fn show_zen_upgrade_notification(&self, zen: i32) -> Result<(), CallbackFailure> {
        // showZenUpgradeNotification always queries FEATURE_WATCH, even before boot complete.
        let package = self.context.package_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(|| CallbackFailure::new(binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("Zen Context PackageManager"))))?;
        let is_watch = package.has_system_feature(Some("android.hardware.type.watch"), 0)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let user = self.context.user_id() as i32;
        let show = self.boot_complete.load(Ordering::Relaxed) && zen != 0 && !is_watch
            && self.settings.secure_for_user("show_zen_upgrade_notification", 0, user)? != 0
            && self.settings.secure_for_user("zen_settings_updated", 0, user)? != 1;
        if is_watch {
            let _ = self.settings.secure_put_int_for_user("show_zen_upgrade_notification", 0,
                self.context.user_id() as i32)?;
        }
        if show {
            let notification = self.create_zen_upgrade_notification()?;
            self._notification_manager.as_ref().ok_or_else(zen_null)?
                .notify_as_user(Some("ZenModeHelper"), 48, &notification, user)?;
            let _ = self.settings.secure_put_int_for_user("show_zen_upgrade_notification", 0, user)?;
        }
        Ok(())
    }

    /// Original onUserSwitched delegates to the same current user/config state as unlock.
    pub fn on_user_switched(&self, user: i32) -> Result<(), CallbackFailure> {
        self.load_config_for_user(user, "onUserSwitched")
    }

    /// Original onUserUnlocked/loadConfigForUser, over the same mUser and config objects.
    pub fn on_user_unlocked(&self, user: i32) -> Result<(), CallbackFailure> {
        self.load_config_for_user(user, "onUserUnlocked")
    }

    fn load_config_for_user(&self, user: i32, reason: &str) -> Result<(), CallbackFailure> {
        if self.user.load(Ordering::Relaxed) == user || user < 0 { return Ok(()); }
        // The original commits mUser before copying/loading; later failure does not undo it.
        self.user.store(user, Ordering::Relaxed);
        if *DEBUG {
            native_framework::native_log_output::debug(native_framework::native_log_output::MAIN,
                "ZenModeHelper", &format!("{reason} u={user}"));
        }
        let config = {
            let _monitor = self.configs_lock.lock();
            let entry = self.configs.lock().unwrap_or_else(|e| e.into_inner())
                .iter().find(|(existing, _)| *existing == user).map(|(_, entry)| entry.clone());
            entry.map(|entry| {
                let data = entry.data.lock().unwrap_or_else(|e| e.into_inner());
                data.clone()
            })
        };
        let config = match config {
            Some(config) => config,
            None => {
                if *DEBUG {
                    native_framework::native_log_output::debug(native_framework::native_log_output::MAIN,
                        "ZenModeHelper", &format!("{reason} generating default config for user {user}"));
                }
                let mut config = self.default_config.clone();
                config.user = user;
                config
            }
        };
        // set_config locks the previous mConfig monitor and releases it before cleanup.
        self.set_config(config, reason, None, 1000, true)?;
        self.clean_up_zen_rules()
    }

    /// Original onSystemReady order on this same restored helper and config monitor.
    pub fn on_system_ready(&self) -> Result<(), CallbackFailure> {
        let audio = native_framework::native_local_services::LocalService::get("android.media.AudioManagerInternal");
        let present = audio.is_some();
        *self.audio_manager_internal.lock().unwrap_or_else(|e| e.into_inner()) = audio;
        if present {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "Zen AudioManagerInternal.setRingerModeDelegate owner is not paired")));
        }
        *self.package_manager.lock().unwrap_or_else(|e| e.into_inner()) = self.context.package_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        self.post_metrics_timer()?;
        self.clean_up_zen_rules()?;
        self.boot_complete.store(true, Ordering::Relaxed);
        self.show_zen_upgrade_notification(self.zen_mode())
    }

    fn clean_up_zen_rules(&self) -> Result<(), CallbackFailure> {
        let now = native_system_time::current_time_millis();
        let active = self.active_entry();
        let _monitor = active.monitor.lock();
        let mut next = active.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let rules: Vec<_> = next.automatic_rules().map(|(key, rule)| (key.to_vec(), rule)).collect();
        for (key, rule) in rules.into_iter().rev() {
            let (created, package) = {
                let rule = rule.lock().unwrap_or_else(|e| e.into_inner());
                (rule.creation_time, rule.package.clone())
            };
            if now.wrapping_sub(created) <= 72 * 60 * 60 * 1000 { continue; }
            if let Some(package) = package {
                let package = zen_scalar(&package)?;
                let pm = self.package_manager.lock().unwrap_or_else(|e| e.into_inner()).clone()
                    .ok_or_else(zen_null)?;
                if pm.package_info_match_any_user(&package)
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?.is_none() {
                    next.remove_automatic_rule(&key);
                }
            }
        }
        self.set_config_locked(ConfigEntry::new(next), "cleanUpZenRules", None, true, 1000, true)?;
        Ok(())
    }

    fn create_zen_upgrade_notification(&self) -> Result<native_framework::native_notification::Notification, CallbackFailure> {
        let string = |id| self.context.context_string_classified(id).map_err(zen_resource_failure)
            .map(|text| text.to_utf16_vec());
        let app_name = string(ids::GLOBAL_ACTION_SETTINGS)?;
        let all_suppressed = self.consolidated_policy().suppressed_visual_effects & 0x1ff == 0x1ff;
        let (title, content, icon) = if all_suppressed {
            (ids::ZEN_UPGRADE_NOTIFICATION_VISD_TITLE, ids::ZEN_UPGRADE_NOTIFICATION_VISD_CONTENT,
                ids::IC_DND_BLOCK_NOTIFICATIONS)
        } else {
            (ids::ZEN_UPGRADE_NOTIFICATION_TITLE, ids::ZEN_UPGRADE_NOTIFICATION_CONTENT, ids::IC_ZEN_24DP)
        };
        let intent = native_framework::native_intent::Intent {
            action: Some("android.settings.ZEN_MODE_ONBOARDING".into()), flags: 0x1000_8000,
            ..Default::default()
        };
        let context = native_framework::native_service_context_client::BuilderContext::from_lease(
            native_framework::native_context_impl::base_notification_builder_context(&self.context)?);
        let tint = context.tint_notification_action_buttons()?;
        let night = context.enable_night_mode()? && context.configuration_ui_mode()? & 0x30 == 0x20;
        let target = context.with_application_info(|info| info.target_sdk)?;
        let builder = native_framework::native_notification::Builder::new("DO_NOT_DISTURB",
            self.context.package_name(), target, tint, night)
            .auto_cancel(true).small_icon(ids::IC_SETTINGS_24DP as i32).large_icon_resource(icon as i32)
            .content_title(string(title)?).content_text(string(content)?);
        let pending = native_framework::native_pending_intent_client::get_activity_notification_update_current(
            &self.context.for_application_attach(), 0, intent)?.map(|pending| pending.as_binder());
        builder.content_intent(pending).auto_cancel(true).local_only(true)
            .substitute_app_name(app_name).big_text_style().build_with_resource_icon(|| {
                let low_ram = native_framework::native_activity_manager_framework::is_low_ram_device_static()?;
                self.context.context_dimension_pixel_size(if low_ram { ids::NOTIFICATION_RIGHT_ICON_SIZE_LOW_RAM }
                    else { ids::NOTIFICATION_RIGHT_ICON_SIZE }).map_err(zen_resource_failure)
            })
    }

    /// Four original atom fields plus the same config/rule policy Proto bytes and UID cache.
    pub fn pull_rules(&self, events: &mut Vec<native_framework::native_stats_event_types::StatsEvent>) -> Result<(), CallbackFailure> {
        let _monitor = self.configs_lock.lock();
        let mut index = 0;
        loop {
            let entry = self.configs.lock().unwrap_or_else(|e| e.into_inner()).get(index).cloned();
            let Some((user, entry)) = entry else { break; };
            let (manual, bypass, policy, rules) = {
                let config = entry.data.lock().unwrap_or_else(|e| e.into_inner());
                (config.manual_rule.clone(), config.channels_bypass_dnd, config.to_zen_policy(),
                    config.automatic_rules().map(|(_, rule)| rule).collect::<Vec<_>>())
            };
            let bytes = policy.to_proto().map_err(CallbackFailure::new)?;
            let mut builder = native_framework::native_stats_event_types::Builder::new_builder();
            builder.set_atom_id(10084); builder.write_int(user); builder.write_boolean(manual.is_some()); builder.write_boolean(bypass);
            builder.write_int(-1); builder.write_string(Some("")); builder.write_int(1000); builder.add_bool_annotation(1, true);
            builder.write_byte_array(&bytes); events.push(builder.build());
            if let Some(rule) = manual { self.rule_to_proto(user, &rule, true, events)?; }
            for rule in rules { self.rule_to_proto(user, &rule, false, events)?; }
            index += 1;
        }
        Ok(())
    }

    fn rule_to_proto(&self, user: i32, shared: &native_framework::native_zen_mode_config::config::RuleRef,
        manual: bool, events: &mut Vec<native_framework::native_stats_event_types::StatsEvent>) -> Result<(), CallbackFailure> {
        let (enabled, mode, mut id, package, enabler, policy) = {
            let rule = shared.lock().unwrap_or_else(|e| e.into_inner());
            (rule.enabled, rule.zen_mode, rule.id.clone(), rule.package.clone(), rule.enabler.clone(), rule.policy.clone())
        };
        if manual { id = Some("MANUAL_RULE".to_utf16_vec()); }
        else if !["EVERY_NIGHT_DEFAULT_RULE", "EVENTS_DEFAULT_RULE"].iter()
            .any(|value| id.as_deref() == Some(value.to_utf16_vec().as_slice())) { id = None; }
        let package = enabler.or(package).unwrap_or_default();
        let package = zen_scalar(&package)?;
        let uid = if package == "android" { 1000 } else {
            let key = format!("{package}|{user}");
            let cached = self.rules_uid_cache.lock().unwrap_or_else(|e| e.into_inner()).iter()
                .find(|(stored, _)| stored == &key).map(|(_, uid)| *uid);
            if let Some(uid) = cached { uid } else {
                let pm = self.package_manager.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or_else(zen_null)?;
                match pm.package_uid_for_user(Some(&package), user)
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
                    Some(uid) => { self.rules_uid_cache.lock().unwrap_or_else(|e| e.into_inner()).push((key, uid)); uid }
                    None => -1,
                }
            }
        };
        let mut builder = native_framework::native_stats_event_types::Builder::new_builder();
        builder.set_atom_id(10084); builder.write_int(user); builder.write_boolean(enabled); builder.write_boolean(false); builder.write_int(mode);
        let id: String = id.as_ref().map(|id| char::decode_utf16(id.iter().copied())
            .map(|unit| unit.unwrap_or('?')).collect()).unwrap_or_default();
        builder.write_string(Some(&id)); builder.write_int(uid); builder.add_bool_annotation(1, true);
        let bytes = policy.map(|policy| policy.to_proto()).transpose().map_err(CallbackFailure::new)?.unwrap_or_default();
        builder.write_byte_array(&bytes); events.push(builder.build());
        Ok(())
    }
}

fn zen_null() -> CallbackFailure {
    native_throwable_sdk::null_pointer_failure()
}
fn zen_scalar(units: &[u16]) -> Result<String, CallbackFailure> {
    String::from_utf16(units).map_err(CallbackFailure::new)
}
fn zen_resource_failure(mut error: ResourceReadError) -> CallbackFailure {
    if let Some(original) = error.original.take() {
        native_framework::native_binder_death::failure::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original))
    } else { CallbackFailure::new(error) }
}

impl zen_settings_observer::ZenSettingEffect for ZenModeHelper {
    fn current_zen_mode(&self) -> i32 { self.zen_mode() }
    fn set_zen_mode_setting(&self, value: i32) -> Result<(), CallbackFailure> {
        self.set_zen_mode_setting_and_upgrade(value)
    }
}

impl zen_mode_conditions::ZenOwnerCallbacks for ZenModeHelper {
    fn on_provider_added(&self, component: &native_framework::native_intent::Utf16ComponentName)
        -> binder::Result<()> {
        let calling_uid = native_framework::native_binder_process::calling_uid() as i32;
        let component_text = String::from_utf16(&component.java_to_string_utf16()).map_err(|_| {
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some("Zen provider component contains a non-scalar UTF-16 unit"))
        })?;
        let reason = format!("zmc.onServiceAdded:{component_text}");
        let active = self.active_entry();
        let config = active.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        self.set_config(config, &reason, Some(component), calling_uid, calling_uid == 1000)
            .map(|_| ()).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn on_condition_changed(&self, condition: Arc<native_framework::native_notification_condition::Condition>)
        -> binder::Result<()> {
        let active = self.active_entry();
        let _monitor = active.monitor.lock();
        let config = active.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let next = ConfigEntry::new(config);
        let matching = {
            let data = next.data.lock().unwrap_or_else(|e| e.into_inner());
            let matches = |shared: &native_framework::native_zen_mode_config::config::RuleRef| {
                let rule = shared.lock().unwrap_or_else(|e| e.into_inner());
                rule.condition_id.as_ref() == Some(condition.id())
                    && rule.condition.as_ref() != Some(condition.as_ref())
            };
            if let Some(manual) = data.manual_rule.as_ref().filter(|rule| matches(rule)) {
                vec![manual.clone()]
            } else {
                data.automatic_rules().filter_map(|(_, shared)|
                    if matches(&shared) { Some(shared) } else { None }).collect()
            }
        };
        let calling_uid = native_framework::native_binder_process::calling_uid() as i32;
        for shared in matching {
            let component = {
                let mut rule = shared.lock().unwrap_or_else(|e| e.into_inner());
                rule.condition = Some((*condition).clone());
                if rule.snoozing && !matches!(condition.state(), 1 | 2) {
                    rule.snoozing = false;
                }
                rule.component.clone()
            };
            self.set_config_locked(next.clone(), "conditionChanged", component.as_ref(), true,
                calling_uid, calling_uid == 1000)
                .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        }
        Ok(())
    }
}
impl ConfigEntry {
    fn new(config: ZenModeConfig) -> Arc<Self> {
        Arc::new(Self { monitor: ReentrantMutex::new(()), data: Mutex::new(config) })
    }
    fn manual_rule(&self) -> Option<native_framework::native_zen_mode_config::config::RuleRef> {
        self.data.lock().unwrap_or_else(|e| e.into_inner()).manual_rule.clone()
    }
    fn clear_manual_rule(&self) {
        self.data.lock().unwrap_or_else(|e| e.into_inner()).manual_rule = None;
    }
    fn automatic_rules(&self) -> Vec<native_framework::native_zen_mode_config::config::RuleRef> {
        self.data.lock().unwrap_or_else(|e| e.into_inner()).automatic_rules()
            .map(|(_, rule)| rule).collect()
    }
}

mod ids { include!(concat!(env!("OUT_DIR"), "/zen_mode_resource_ids.rs")); }

/// The one Context.Resources.getXml cursor. `close` runs before releasing its owner handle on
/// every return, including an unwind through ZenModeConfig's parser, as in Java's finally.
struct ContextXmlReader(XmlResourceParser);
impl Drop for ContextXmlReader { fn drop(&mut self) { self.0.close(); } }

struct ContextXmlElement { name: String, attributes: Vec<XmlResourceAttribute> }
// The Resources producer retains a concrete Throwable. Only its proven Exception branch
// enters the original numeric-default/unsafeBoolean catch; opaque Native errors are not caught.
fn resource_getter_is_exception(error: &ResourceReadError) -> bool {
    error.original.as_ref().and_then(|original| unsafe {
        original.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref()
    }).map_or(false, |operations| !operations.java_error && !operations.thread_death)
}

// No compiled-resource default-config consumer invokes a strict numeric getter today.
// A reached Resource Exception would require ForcedTypedXmlPullParser's original checked
// wrapper producer; retain the actual source and report that P1 there, never misclassify it
// as a stream IOException or silently use a numeric default.
#[derive(Debug)]
struct StrictNumericWrapperUnavailable(ResourceReadError);
impl std::fmt::Display for StrictNumericWrapperUnavailable {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("P1: compiled XML strict numeric checked-XmlPullParserException wrapper unavailable")
    }
}
impl std::error::Error for StrictNumericWrapperUnavailable {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.0) }
}
fn strict_numeric_source(error: ResourceReadError) -> io::Error {
    if resource_getter_is_exception(&error) {
        io::Error::new(io::ErrorKind::Other, StrictNumericWrapperUnavailable(error))
    } else {
        io::Error::new(io::ErrorKind::Other, error)
    }
}
impl ContextXmlElement {
    // TypedXmlPullParser.getAttributeIndex(null,name) accepts the first matching name in ANY
    // namespace. This differs from XmlBlock's ordinary getAttributeValue(null,name) below.
    fn typed_value(&self, name: &str) -> Result<Option<AttributeValue>, ResourceReadError> {
        match self.attributes.iter().find(|attribute| attribute.name == name) {
            Some(attribute) => attribute.value_classified()
                .map(|value| value.map(AttributeValue::String)),
            None => Ok(None),
        }
    }
}
impl TypedElement for ContextXmlElement {
    fn name(&self) -> &str { &self.name }
    fn read_utf16(&self, name: &str) -> io::Result<Option<Vec<u16>>> {
        match self.attributes.iter().find(|attribute|
            attribute.name == name && attribute.namespace.is_none()) {
            Some(attribute) => attribute.value_classified()
                .map(|value| value.map(|value| value.to_utf16_vec()))
                .map_err(|error| io::Error::new(io::ErrorKind::Other, error)),
            None => Ok(None),
        }
    }
    fn integer(&self, name: &str, default: i32) -> io::Result<i32> {
        match self.typed_value(name) {
            Ok(value) => Ok(value.and_then(|value| value.as_i32()).unwrap_or(default)),
            Err(error) if resource_getter_is_exception(&error) => Ok(default),
            Err(error) => Err(io::Error::new(io::ErrorKind::Other, error)),
        }
    }
    fn strict_integer(&self, name: &str) -> io::Result<i32> {
        if !self.attributes.iter().any(|attribute| attribute.name == name) {
            return Err(io::Error::new(io::ErrorKind::Other,
                IntAttributeError::Missing(name.to_owned())));
        }
        self.typed_value(name).map_err(strict_numeric_source)?
            .and_then(|value| value.as_i32())
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                IntAttributeError::InvalidAttribute(name.to_owned())))
    }
    fn double(&self, name: &str) -> io::Result<f64> {
        let value = self.typed_value(name).map_err(strict_numeric_source)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                DoubleAttributeError::Missing(name.to_owned())))?;
        native_framework::native_xml::double_value(name, &value)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))
    }
    fn optional_boolean(&self, name: &str) -> io::Result<Option<bool>> {
        match self.typed_value(name) {
            Ok(value) => Ok(value.and_then(|value| value.as_bool())),
            Err(error) if resource_getter_is_exception(&error) => Ok(None),
            Err(error) => Err(io::Error::new(io::ErrorKind::Other, error)),
        }
    }
}
impl PullReader for ContextXmlReader {
    type Element = ContextXmlElement;
    fn next_event(&mut self) -> io::Result<Event<Self::Element>> {
        loop {
            let event = self.0.next_event_classified().map_err(|error|
                io::Error::new(io::ErrorKind::InvalidData, error))?;
            match event.event_type {
                2 => return Ok(Event::Start(ContextXmlElement {
                    name: event.name.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData,
                        "Resources XML START_TAG has no name"))?,
                    attributes: self.0.attributes_classified().map_err(|error|
                        io::Error::new(io::ErrorKind::InvalidData, error))?,
                })),
                3 => return Ok(Event::End {
                    name: event.name.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData,
                        "Resources XML END_TAG has no name"))?,
                    depth: usize::try_from(event.depth).map_err(|error|
                        io::Error::new(io::ErrorKind::InvalidData, error))?,
                }),
                4 => return Ok(Event::Text(event.text.unwrap_or_default())),
                1 => return Ok(Event::EndDocument),
                _ => {},
            }
        }
    }
}

/// A default-resource failure that cannot be treated as an empty Zen configuration unless the
/// Resources producer identifies the original caught exception and supplies its log readout.
#[derive(Debug)]
pub enum DefaultConfigReadError {
    /// Context.Resources.getXml failed without a producer-proven caught exception.
    Open(ResourceReadError),
    /// Pull parsing or ZenModeConfig decoding failed without the original Throwable readout.
    Config(ConfigReadError),
    /// An otherwise catchable Resources exception lacked its original logging capability.
    MissingThrowable,
    /// Log.w(tag, message, original exception) failed with its owned printer payload intact.
    Log(native_framework::native_log_wtf::LogPrintFailure),
}
impl std::fmt::Display for DefaultConfigReadError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Open(error) => error.fmt(output),
            Self::Config(error) => error.fmt(output),
            Self::MissingThrowable => output.write_str("Zen default XML caught exception has no original Throwable readout"),
            Self::Log(error) => error.fmt(output),
        }
    }
}
impl std::error::Error for DefaultConfigReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Open(error) => Some(error), Self::Config(error) => Some(error),
            Self::Log(error) => Some(error), _ => None }
    }
}

// Boxing this error merely to satisfy a lint would change every original Throwable lease's
// ownership path through readDefaultConfig's catch; keep the typed payload intact.
#[allow(clippy::result_large_err)]
fn log_default_config_exception(original: &binder::LocalException)
    -> Result<bool, DefaultConfigReadError> {
    let operations = unsafe { original.readout()
        .cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref() }
        .ok_or(DefaultConfigReadError::MissingThrowable)?;
    // readDefaultConfig catches Exception, not Error or ThreadDeath. An unclassified bridge
    // failure has no original Throwable and never enters this branch.
    if operations.java_error || operations.thread_death { return Ok(false); }
    let view = native_throwable_print_abi::BorrowedException {
        context: original.object(), operations: *operations,
    };
    unsafe { native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::MAIN, 5,
        &"ZenModeHelper".to_utf16_vec(),
        &"Error reading default zen mode config from resource".to_utf16_vec(),
        view) }.map_err(|failure| DefaultConfigReadError::Log(failure.into()))?;
    Ok(true)
}

// Preserve the same classified parse error and original Throwable through this catch boundary.
#[allow(clippy::result_large_err)]
fn catch_default_config_parse(error: ConfigReadError)
    -> Result<ZenModeConfig, DefaultConfigReadError> {
    let original = match &error {
        ConfigReadError::Input(input) | ConfigReadError::Value(input) => input.get_ref()
            .and_then(|source| source.downcast_ref::<ResourceReadError>())
            .and_then(|resource| resource.original.as_ref()),
        ConfigReadError::UnexpectedEnd(original) => Some(original),
    };
    if let Some(original) = original {
        if log_default_config_exception(original)? { return Ok(ZenModeConfig::default()); }
    }
    Err(DefaultConfigReadError::Config(error))
}

/// Original `readDefaultConfig(mContext.getResources())`: opening uses the retained Context's
/// ResourcesImpl, not a process-global assets snapshot. Producer-proven caught exceptions are
/// logged with their original Throwable and fall back; unknown bridge/value failures remain
/// explicit instead of being mistaken for an empty config.
// LogPrintFailure owns the original CallResult, including primary/suppressed print failures;
// boxing it merely to satisfy this lint would allocate on the exception logging path.
#[allow(clippy::result_large_err)]
pub fn read_default_config(context: &NativeApplicationContext)
    -> Result<ZenModeConfig, DefaultConfigReadError> {
    let parser = match context.context_xml_classified(ids::DEFAULT_ZEN_MODE_CONFIG) {
        Ok(parser) => parser,
        Err(error) => {
            if let Some(original) = error.original.as_ref() {
                if log_default_config_exception(original)? { return Ok(ZenModeConfig::default()); }
            }
            return Err(DefaultConfigReadError::Open(error));
        }
    };
    let mut reader = ContextXmlReader(parser);
    loop {
        let event = match reader.next_event() {
            Ok(event) => event,
            Err(error) => return catch_default_config_parse(ConfigReadError::Input(error)),
        };
        match event {
            Event::Start(element) => {
                let parsed = match ZenModeConfig::read_xml(&element, &mut reader) {
                    Ok(parsed) => parsed,
                    Err(error) => return catch_default_config_parse(error),
                };
                if let Some(config) = parsed { return Ok(config); }
            }
            Event::EndDocument => return Ok(ZenModeConfig::default()),
            _ => {},
        }
    }
}

/// Constructor/locale update step, outside readDefaultConfig's exception fallback boundary.
/// Queries each name only when its corresponding default rule is actually present.
pub fn update_default_automatic_rule_names(config: &mut ZenModeConfig,
    context: &NativeApplicationContext) -> Result<(), ResourceReadError> {
    for shared in config.automatic_rule_values_mut() {
        let id = shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).id.clone();
        let Some(id) = id else { continue; };
        let resource = if id.iter().copied().eq("EVENTS_DEFAULT_RULE".encode_utf16()) {
            ids::ZEN_MODE_DEFAULT_EVENTS_NAME
        } else if id.iter().copied().eq("EVERY_NIGHT_DEFAULT_RULE".encode_utf16()) {
            ids::ZEN_MODE_DEFAULT_EVERY_NIGHT_NAME
        } else { continue; };
        let name = context.context_string_classified(resource)?;
        shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).name =
            Some(name.to_utf16_vec());
    }
    Ok(())
}

/// `readXml` performs this write only after a non-null ZenModeConfig has been read and rule
/// migration completed, but before entering `synchronized(mConfig)` / `setConfigLocked`.
/// Settings.Secure's boolean result is ignored by Java; only its uncaught failure propagates.
pub fn mark_read_xml_settings(settings: &NativeSettingsIntClient, config_version: i32,
    user_id: i32) -> Result<(), CallbackFailure> {
    let name = if config_version < 8 { "show_zen_upgrade_notification" }
        else { "zen_settings_updated" };
    let user = if user_id == -1 { 0 } else { user_id };
    let _ = settings.secure_put_int_for_user(name, 1, user)?;
    Ok(())
}

/// `updateConfigAndZenModeLocked` writes this ETAG after the config/policy callbacks and
/// before `evaluateZenMode`. `ZenModeConfig.hashCode` is the original Java value hash;
/// false from Settings.Global.putString does not abort that original control flow.
pub fn write_config_etag(settings: &NativeSettingsIntClient, config: &ZenModeConfig)
    -> Result<(), CallbackFailure> {
    let _ = settings.global_put_string("zen_mode_config_etag", &config.java_hash_code().to_string())?;
    Ok(())
}

/// `evaluateZenMode` calls this after computing and assigning `mZenMode`, before updating the
/// consolidated policy. The caller retains the original ringer/Handler/callback sequence.
pub fn write_zen_mode_setting(settings: &NativeSettingsIntClient, zen: i32)
    -> Result<(), CallbackFailure> {
    let _ = settings.global_put_int("zen_mode", zen)?;
    Ok(())
}

/// `ZenModeHelper.computeZenMode` on the retained active config.  The manual rule wins
/// without consulting Secure Settings. Automatic rules keep the config's ArrayMap order;
/// each newly most-severe active rule reads the same Context resolver's Secure value and
/// conditionally writes the suggestion flag before selecting that rule. A disabled rule is
/// still evaluated earlier by ZenModeConditions, but is not active here.
pub fn compute_zen_mode(settings: &NativeSettingsIntClient, config: &ZenModeConfig,
    context_user_id: i32) -> Result<i32, CallbackFailure> {
    if let Some(manual) = &config.manual_rule {
        return Ok(manual.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).zen_mode);
    }
    let severity = |zen| match zen { 1 => 1, 3 => 2, 2 => 3, _ => 0 };
    let mut zen = 0;
    for (_, shared) in config.automatic_rules() {
        let rule = shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if rule.is_automatic_active() && severity(rule.zen_mode) > severity(zen) {
            let next_zen = rule.zen_mode;
            drop(rule);
            if settings.secure_for_user("zen_settings_suggestion_viewed", 1,
                context_user_id)? == 0 {
                let _ = settings.secure_put_int_for_user("show_zen_settings_suggestion", 1,
                    context_user_id)?;
            }
            zen = next_zen;
        }
    }
    Ok(zen)
}

/// `ZenModeHelper.updateConsolidatedPolicy` over the *active* config after a policy/config
/// change. Disabled rules remain in the config and are evaluated by ZenModeConditions, but
/// contribute no policy here. ArrayMap order matters because `ZenPolicy.apply` is not a
/// commutative union when an earlier rule disallows a category.
pub fn consolidated_policy(config: &ZenModeConfig) -> Policy {
    fn apply_custom(result: &mut ZenPolicy, rule: &ZenRule) {
        match rule.zen_mode {
            2 => {
                let mut silent = ZenPolicy::default();
                silent.allow_all_sounds(false);
                result.apply(Some(&silent));
            }
            3 => {
                let mut alarms = ZenPolicy::default();
                alarms.allow_all_sounds(false);
                alarms.allow_category(Category::Alarms, true);
                alarms.allow_category(Category::Media, true);
                result.apply(Some(&alarms));
            }
            _ => result.apply(rule.policy.as_ref()),
        }
    }
    let mut merged = ZenPolicy::default();
    if let Some(manual) = config.manual_rule.as_ref() {
        let rule = manual.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        apply_custom(&mut merged, &rule);
    }
    for (_, shared) in config.automatic_rules() {
        let rule = shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if rule.is_automatic_active() { apply_custom(&mut merged, &rule); }
    }
    config.to_notification_policy_with(&merged)
}

/// Original `evaluateZenMode` ringer gate; a policy-only change matters solely while in
/// PRIORITY interruptions. The Handler still receives updateRingerAndAudio even when false.
pub fn should_apply_to_ringer(set_ringer_mode: bool, zen: i32, old_zen: i32,
    old_policy_hash: i32, new_policy_hash: i32) -> bool {
    set_ringer_mode && (zen != old_zen || zen == 1 && old_policy_hash != new_policy_hash)
}

/// Failures before `setConfigLocked` are not reclassified as a corrupt AtomicFile. In
/// particular, a missing in-memory default-rule alias cannot be replaced with copied rules:
/// the Java reset branch inserts references to the same rule objects from `mDefaultConfig`.
#[derive(Debug)]
pub enum ReadPolicyError {
    /// The shared TypedXml reader or ZenModeConfig value parser failed.
    Config(ConfigReadError),
    /// The actual Settings provider write failed; the owner lease remains intact.
    Settings(CallbackFailure),
    /// The concrete ZenModeHelper active-config effect failed.
    Commit(CallbackFailure),
}

/// Ordinary `readXml(parser, false, USER_ALL)` reached from NMS.loadPolicyFile. This owns the
/// parser/upgrade/Settings ordering but requires the caller's *real* `setConfigLocked` closure;
/// it never treats a parsed config or a successful Settings write as active Zen readiness.
pub fn read_existing_policy_xml<R: PullReader>(root: &R::Element, reader: &mut R,
    settings: &NativeSettingsIntClient,
    default_config: &ZenModeConfig,
    set_config_locked: impl FnOnce(ZenModeConfig, &str) -> Result<bool, CallbackFailure>)
    -> Result<(), ReadPolicyError> {
    let Some(mut config) = ZenModeConfig::read_xml(root, reader).map_err(ReadPolicyError::Config)?
        else { return Ok(()); };
    let has_default_rules = ["EVERY_NIGHT_DEFAULT_RULE", "EVENTS_DEFAULT_RULE"]
        .into_iter().all(|name| config.automatic_rules().any(|(id, _)|
            id.iter().copied().eq(name.encode_utf16())));
    let all_rules_disabled = config.automatic_rules().all(|(_, shared)|
        !shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).enabled);
    let reset_rules = !has_default_rules && all_rules_disabled && config.version < 8;
    if reset_rules { config.reset_automatic_rules_to_default_objects(default_config); }
    // NMS's ordinary policy load passes USER_ALL=-1, resolved here to USER_SYSTEM=0.
    mark_read_xml_settings(settings, config.version, -1).map_err(ReadPolicyError::Settings)?;
    let reason = if reset_rules { "readXml, reset to default rules" } else { "readXml" };
    let _ = set_config_locked(config, reason).map_err(ReadPolicyError::Commit)?;
    Ok(())
}
