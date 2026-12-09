// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! FeatureFlagsDebug's reached ReleasedFlag reads, including the original
//! name/id migration, Exception-only erasure and separate server queries.
//! This does not implement FeatureFlagsDebugStartable.init or issue listeners.
use super::boolean_serializer::{self, ReadFailure, units};
use crate::{concurrency::executor_impl::ExecutorImpl, settings::user_tracker::UserTracker,
    wakefulness_lifecycle::WakefulnessLifecycle};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{ContentResolver, Context};
use native_handler_runtime::{CallbackFailure, Handler};
use std::{collections::BTreeMap, sync::{Arc, Mutex}};

#[derive(Clone, Copy)]
pub struct ReleasedFlag { pub id: i32, pub name: &'static str, pub namespace: &'static str }
pub const LOCKSCREEN_WITHOUT_SECURE_LOCK_WHEN_DREAMING: ReleasedFlag = ReleasedFlag {
    id: 208, name: "lockscreen_without_secure_lock_when_dreaming", namespace: "systemui" };
pub const MEDIA_NEARBY_DEVICES: ReleasedFlag = ReleasedFlag {
    id: 903, name: "media_nearby_devices", namespace: "systemui" };
pub const MEDIA_MUTE_AWAIT: ReleasedFlag = ReleasedFlag {
    id: 904, name: "media_mute_await", namespace: "systemui" };

/// Original FlagSettingsHelper and FlagManager constructor fields. The
/// SettingsObserver's Handler is resident, but no observer Transport or
/// provider registration is issued before addListener, just as in AOSP.
pub struct FlagManager {
    resolver: ContentResolver,
    _handler: Handler,
    resolver_user: i32,
}
impl FlagManager {
    pub fn new(context: InwardApplicationContext, handler: Handler)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = context.rooted()?;
        let original = Context::from_borrowed(source.as_abi());
        let resolver = original.content_resolver()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        // The original resolver was constructed by this exact Context.
        // Its immutable user is the same captured Context user, not the
        // current-user target used by GlobalSettingsImpl for writes.
        let resolver_user = original.registration_user_id();
        Ok(Arc::new(Self { resolver, _handler: handler, resolver_user }))
    }
    fn read(&self, key: &str, table: u32) -> Result<Option<bool>, ReadFailure> {
        let data = native_settings_app_sdk::read_app(
            &self.resolver.resolver_client(), table, self.resolver_user, &settings_key(key))
            .map_err(|error| ReadFailure::original(error.into_callback_failure()))?;
        boolean_serializer::read(data.as_deref().map(units).as_deref())
    }
}

/// Same GlobalSettingsImpl resolver/UserTracker. USER_CURRENT is resolved at
/// every call before Settings, not cached at construction.
pub struct GlobalSettings {
    resolver: ContentResolver,
    resolver_user: i32,
    user_tracker: Arc<dyn UserTracker>,
}
impl GlobalSettings {
    pub fn new(resolver: ContentResolver, resolver_user: i32,
        user_tracker: Arc<dyn UserTracker>) -> Arc<Self> {
        Arc::new(Self { resolver, resolver_user, user_tracker })
    }
    fn put_current(&self, key: &str, value: &str) -> Result<(), CallbackFailure> {
        let user = self.user_tracker.user_id()?;
        // Return Boolean is deliberately ignored by the same original caller.
        native_settings_app_sdk::global_put_string_for_user(
            &self.resolver.resolver_client(), self.resolver_user, user,
            &settings_key(key), Some(value))
            .map(|_| ()).map_err(native_content_error::ContentError::into_callback_failure)
    }
}

/// Actual ServerFlagReaderImpl constructor arguments. Its listener list and
/// callback have no external publication until listenForChanges; the selected
/// reads do not perform that separate registration.
pub struct ServerFlagReader {
    _namespace: &'static str,
    _executor: Arc<ExecutorImpl>,
    _is_test_harness: bool,
}
impl ServerFlagReader {
    pub fn new(executor: Arc<ExecutorImpl>, is_test_harness: bool) -> Arc<Self> {
        Arc::new(Self { _namespace: "systemui", _executor: executor,
            _is_test_harness: is_test_harness })
    }
    fn has_override(&self, namespace: &str, name: &str) -> Result<bool, CallbackFailure> {
        if namespace.trim().is_empty() || name.trim().is_empty() { return Ok(false); }
        native_device_config_read::get_property(namespace, name)
            .map(|value| value.is_some()).map_err(|error| error.into_callback_failure())
    }
    fn read_override(&self, namespace: &str, name: &str, default: bool)
        -> Result<bool, CallbackFailure> {
        if namespace.trim().is_empty() || name.trim().is_empty() { return Ok(false); }
        native_device_config_read::get_boolean(namespace, name, default)
            .map_err(|error| error.into_callback_failure())
    }
}

pub struct FeatureFlagsDebug {
    flags: Arc<FlagManager>,
    global_settings: Arc<GlobalSettings>,
    server: Arc<ServerFlagReader>,
    boolean_cache: Mutex<BTreeMap<&'static str, bool>>,
    _context: InwardApplicationContext,
    _resources: native_context_sdk::Resources,
    _restarter: Arc<ConditionalRestarterState>,
}
impl FeatureFlagsDebug {
    /// The selected provider supplies the actual already-constructed original
    /// fields. Unused pure-VM fields do not manufacture registrations here.
    pub fn new(flags: Arc<FlagManager>, context: InwardApplicationContext,
        global_settings: Arc<GlobalSettings>, resources: native_context_sdk::Resources,
        server: Arc<ServerFlagReader>, restarter: Arc<ConditionalRestarterState>) -> Arc<Self> {
        Arc::new(Self { flags, global_settings, server,
            boolean_cache: Mutex::new(BTreeMap::new()), _context: context,
            _resources: resources, _restarter: restarter })
    }
    pub fn is_enabled(&self, flag: ReleasedFlag) -> Result<bool, CallbackFailure> {
        let attempted = (|| {
            if let Some(value) = self.boolean_cache.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(flag.name).copied() {
                return Ok(value);
            }
            let mut value = self.local(flag.name, 0)?;
            if value.is_none() {
                let id = flag.id.to_string();
                value = self.local(&id, 1)?;
                if let Some(value) = value { self.set_internal(flag.name, value)?; }
            }
            // This query is unconditional even when the local value is set.
            // ReleasedFlag defaults true, so the original !default TEAMFOOD
            // clause does not run. Do not turn the two queries into one cache.
            let _has_server_override = self.server.has_override(flag.namespace, flag.name)?;
            let value = match value {
                Some(value) => value,
                None => self.server.read_override(flag.namespace, flag.name, true)?,
            };
            self.boolean_cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(flag.name, value);
            Ok(value)
        })();
        attempted
    }
    fn local(&self, key: &str, table: u32) -> Result<Option<bool>, CallbackFailure> {
        match self.flags.read(key, table) {
            Ok(value) => Ok(value),
            Err(error) if error.caught_exception => {
                self.global_settings.put_current(key, "")?;
                log_info(&format!("Erase name {key}"))?;
                Ok(None)
            }
            Err(error) => Err(error.original),
        }
    }
    fn set_internal(&self, name: &str, value: bool) -> Result<(), CallbackFailure> {
        let Some(data) = boolean_serializer::write(value)? else {
            return native_log_output::warning_nullable(native_log_output::MAIN,
                Some(&units("SysUIFlags")),
                Some(&units(&format!("Failed to set flag {name} to {value}")))).map(|_| ());
        };
        // Serializer emits only the original ASCII Boolean object here.
        self.global_settings.put_current(name, &String::from_utf16(&data)
            .expect("original BooleanFlagSerializer has no unpaired UTF-16 units"))
    }
}
/// Original ConditionalRestarter constructor's still-idle state. Its actual
/// IStatusBarService and ScreenIdleCondition arguments are evaluated before
/// FeatureFlagsDebug construction. No job, listener or restart is issued by
/// this constructor; reached restart methods belong to a later component.
pub struct ConditionalRestarterState {
    _status_bar: binder::SpIBinder,
    _wakefulness: Arc<WakefulnessLifecycle>,
    _background: Arc<ExecutorImpl>,
    _restart_delay_sec: i64,
    _pending_reason: String,
    _android_restart_requested: bool,
    _screen_idle_listeners_added: bool,
}
impl ConditionalRestarterState {
    pub fn new(status_bar: binder::SpIBinder, wakefulness: Arc<WakefulnessLifecycle>,
        background: Arc<ExecutorImpl>) -> Arc<Self> {
        Arc::new(Self { _status_bar: status_bar, _wakefulness: wakefulness,
            _background: background, _restart_delay_sec: 1,
            _pending_reason: String::new(), _android_restart_requested: false,
            _screen_idle_listeners_added: false })
    }
}
fn settings_key(key: &str) -> String { format!("systemui/flags/{key}") }
fn log_info(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::info_nullable(native_log_output::MAIN, Some(&units("SysUIFlags")),
        Some(&units(message))).map(|_| ())
}
