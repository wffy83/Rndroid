// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverChange,
    ContentObserverRegistration, ContentObserverServiceEndpoint, NativeContentObserverTransport};
use native_framework::native_content_settings_client::NativeBroadcastSettingsClient;
use native_device_config_read::{NativeDeviceConfigListenerRegistration};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use std::sync::{Arc, Mutex, MutexGuard};
const NAMESPACE: &str = "activity_manager_native_boot";
const MAX_RUNNING_PROCESS_QUEUES: usize = 4;
const EXTRA_RUNNING_URGENT_PROCESS_QUEUES: usize = 1;
const MAX_CONSECUTIVE_URGENT_DISPATCHES: usize = 3;
const MAX_CONSECUTIVE_NORMAL_DISPATCHES: usize = 10;
const MAX_PENDING_BROADCASTS: usize = 256;
const DELAY_NORMAL_MILLIS: i64 = 500;
const DELAY_URGENT_MILLIS: i64 = -120_000;
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> { mutex.lock().unwrap_or_else(|error| error.into_inner()) }
#[derive(Clone, Copy, Debug)]
pub(crate) struct BroadcastConstantsState {
    pub foreground_timeout_millis: u64, pub background_timeout_millis: u64,
    pub allow_bg_activity_start_timeout_millis: u64, pub max_running_process_queues: usize,
    pub extra_running_urgent_process_queues: usize, pub max_consecutive_urgent_dispatches: usize,
    pub max_consecutive_normal_dispatches: usize, pub max_pending_broadcasts: usize,
    pub delay_normal_millis: i64, pub delay_urgent_millis: i64,
    pub delay_foreground_process_millis: i64, pub delay_persistent_process_millis: i64,
    pub delay_cached_millis: i64,
}
impl BroadcastConstantsState {
    fn default_for(foreground: bool) -> Self { Self {
        foreground_timeout_millis: if foreground { 10_000 } else { 60_000 },
        background_timeout_millis: if foreground { 10_000 } else { 60_000 },
        allow_bg_activity_start_timeout_millis: 10_000,
        max_running_process_queues: MAX_RUNNING_PROCESS_QUEUES,
        extra_running_urgent_process_queues: EXTRA_RUNNING_URGENT_PROCESS_QUEUES,
        max_consecutive_urgent_dispatches: MAX_CONSECUTIVE_URGENT_DISPATCHES,
        max_consecutive_normal_dispatches: MAX_CONSECUTIVE_NORMAL_DISPATCHES,
        max_pending_broadcasts: MAX_PENDING_BROADCASTS, delay_normal_millis: DELAY_NORMAL_MILLIS,
        delay_urgent_millis: DELAY_URGENT_MILLIS,
        delay_foreground_process_millis: -120_000,
        delay_persistent_process_millis: -120_000, delay_cached_millis: 120_000,
    }}
}
struct ObserverState { setting: ContentObserverRegistration, device_config: NativeDeviceConfigListenerRegistration }
pub(crate) struct BroadcastConstants { foreground: bool, state: Mutex<BroadcastConstantsState>, observer: Mutex<Option<ObserverState>> }
impl BroadcastConstants {
    pub(crate) fn new(foreground: bool) -> Result<Arc<Self>, String> { Ok(Arc::new(Self { foreground, state: Mutex::new(BroadcastConstantsState::default_for(foreground)), observer: Mutex::new(None) })) }
    pub(crate) fn snapshot(&self) -> BroadcastConstantsState { *lock(&self.state) }
    pub(crate) fn start_observing(self: &Arc<Self>, settings: NativeBroadcastSettingsClient,
        service: Arc<dyn ContentObserverServiceEndpoint>, config: SystemServerDeviceConfig,
        handler: &Handler, target_sdk: i32, uncaught_failure: fn(&str) -> !) -> Result<(), String> {
        if lock(&self.observer).is_some() { return Err("BroadcastConstants observer already started".to_owned()); }
        let owner = Arc::downgrade(self); let callback_settings = settings.clone();
        let observer = NativeContentObserverTransport::new(allocate_content_observer_id(), Some(Arc::new(HandlerExecutor::new(handler))), Arc::new(move |_change: ContentObserverChange| {
            let Some(owner) = owner.upgrade() else { return; }; if let Err(error) = owner.refresh_settings(&callback_settings) { uncaught_failure(&error); }
        })).map_err(|error| format!("constructing BroadcastConstants observer: {error}"))?;
        let registration = if self.foreground { settings.register_foreground_observer(service, observer, target_sdk)? } else { settings.register_background_observer(service, observer, target_sdk)? };
        self.refresh_settings(&settings)?;
        let owner = Arc::downgrade(self);
        let property_registration = config.register_namespace_listener(NAMESPACE, Arc::new(HandlerExecutor::new(handler)), Arc::new(move |_| {
            let Some(owner) = owner.upgrade() else { return; }; if let Err(error) = owner.refresh_device_config() { uncaught_failure(&error); }
        })).map_err(|error| format!("registering BroadcastConstants DeviceConfig: {error}"))?;
        self.refresh_device_config()?;
        let mut slot = lock(&self.observer); if slot.is_some() { let _ = property_registration.unregister(); drop(registration); return Err("BroadcastConstants observer attached concurrently".to_owned()); }
        *slot = Some(ObserverState { setting: registration, device_config: property_registration }); Ok(())
    }
    fn refresh_settings(&self, settings: &NativeBroadcastSettingsClient) -> Result<(), String> {
        let value = if self.foreground { settings.foreground_constants()? } else { settings.background_constants()? }; let Some(value) = value else { return Ok(()); };
        let mut values = std::collections::BTreeMap::new(); for pair in value.split(',') { let Some((key, val)) = pair.split_once('=') else { return Ok(()); }; values.insert(key.trim(), val.trim()); }
        let mut state = lock(&self.state); if let Some(v) = values.get("bcast_timeout").and_then(|v| v.parse().ok()) { if self.foreground { state.foreground_timeout_millis = v; } else { state.background_timeout_millis = v; } }
        if let Some(v) = values.get("bcast_allow_bg_activity_start_timeout").and_then(|v| v.parse().ok()) { state.allow_bg_activity_start_timeout_millis = v; } Ok(())
    }
    fn refresh_device_config(&self) -> Result<(), String> {
        let mut state = lock(&self.state);
        // BroadcastConstants.propertyOverrideFor() gives persist.sys.* precedence over
        // persist.device_config.* for every native-boot value, not just the queue count.
        let int = |name: &str, default: i32| {
            let sys = format!("persist.sys.{NAMESPACE}.{name}");
            let device = format!("persist.device_config.{NAMESPACE}.{name}");
            let value = native_framework::native_system_properties::get(&sys).ok()
                .filter(|value| !value.is_empty())
                .and_then(|_| native_framework::native_system_properties::get_int(&sys, default).ok())
                .or_else(|| native_framework::native_system_properties::get_int(&device, default).ok())
                .unwrap_or(default);
            value.max(0) as usize
        };
        let long = |name: &str, default: i64| {
            let sys = format!("persist.sys.{NAMESPACE}.{name}");
            let device = format!("persist.device_config.{NAMESPACE}.{name}");
            native_framework::native_system_properties::get(&sys).ok()
                .filter(|value| !value.is_empty())
                .and_then(|_| native_framework::native_system_properties::get_long(&sys, default).ok())
                .or_else(|| native_framework::native_system_properties::get_long(&device, default).ok())
                .unwrap_or(default)
        };
        state.max_running_process_queues = int("bcast_max_running_process_queues", 4);
        state.extra_running_urgent_process_queues = int("bcast_extra_running_urgent_process_queues", 1);
        state.max_consecutive_urgent_dispatches = int("bcast_max_consecutive_urgent_dispatches", 3);
        state.max_consecutive_normal_dispatches = int("bcast_max_consecutive_normal_dispatches", 10);
        state.max_pending_broadcasts = int("bcast_max_pending_broadcasts", 256);
        state.delay_normal_millis = long("bcast_delay_normal_millis", 500);
        state.delay_urgent_millis = long("bcast_delay_urgent_millis", -120_000);
        state.delay_foreground_process_millis = long("bcast_delay_foreground_proc_millis", -120_000);
        state.delay_persistent_process_millis = long("bcast_delay_persistent_proc_millis", -120_000);
        state.delay_cached_millis = long("bcast_delay_cached_millis", 120_000);
        Ok(())
    }
}
impl Drop for BroadcastConstants { fn drop(&mut self) { if let Some(observer) = lock(&self.observer).take() { let _ = observer.device_config.unregister(); drop(observer.setting); } } }
