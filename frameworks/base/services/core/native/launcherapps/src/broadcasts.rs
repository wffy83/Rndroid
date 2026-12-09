// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LauncherApps' original two inner receivers and PackageMonitor registration. The same
//! receiver objects survive register/unregister; Context/LoadedApk owns their dispatchers.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_launcher_apps_owner::model::*;
use native_framework::native_activity_thread_runtime::{self as activity_thread,
    BroadcastDelivery, BroadcastPendingResult, NativeApplicationContext, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeRegisteredReceiver, ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use native_framework::native_intent::IntentFilter;
use native_framework::native_package_monitor::{PackageMonitorContext, PackageMonitorRegistration,
    PackageEvents, PackageCallbacks};
use crate::native_package_service::system_data_loader_removal_consumer::{
    PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec as RemovalCodec,
    PackageSystemDataLoaderRemovalVisibilityAllowListExtra as VisibilityExtra};
use std::sync::{Arc, Mutex};

const REMOVED_CLASS: &str = "com.android.server.pm.LauncherAppsService$LauncherAppsImpl$PackageRemovedListener";
const MONITOR_CLASS: &str = "com.android.server.pm.LauncherAppsService$LauncherAppsImpl$MyPackageMonitor";
fn original(error: LauncherAppsError) -> CallbackFailure {
    match error { LauncherAppsError::Original(original) => original, error => CallbackFailure::new(error) }
}
fn opaque(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message.into()))
}
fn names(values: Option<&[Option<String>]>) -> Result<Vec<String>, CallbackFailure> {
    let values = values.ok_or_else(|| native_framework::native_throwable_sdk::null_pointer_message(None))?;
    values.iter().map(|value| value.clone().ok_or_else(|| opaque(
        "LauncherApps package callback nullable-element projection is not paired"))).collect()
}

struct Receivers { removed: NativeBroadcastReceiverObject, monitor: NativeBroadcastReceiverObject }
/// Original Context, Handler, inner PackageMonitor and receiver fields, not another event bus.
pub struct LauncherAppsBroadcastAdapter {
    context: PackageMonitorContext,
    handler: Handler,
    monitor: PackageMonitorRegistration,
    receivers: Mutex<Option<Arc<Receivers>>>,
    removed_registration: Mutex<Option<Arc<NativeRegisteredReceiver>>>,
}
impl LauncherAppsBroadcastAdapter {
    pub fn new(context: NativeApplicationContext, handler: Handler) -> Self {
        let package = PackageMonitorContext { package_name: context.package_name(),
            feature_id: context.attribution_tag().map(str::to_owned), user_id: context.registration_user_id(),
            application_context: context };
        Self { context: package, handler,
            monitor: PackageMonitorRegistration::new(native_framework::native_process_uid::my_uid() as u32),
            receivers: Mutex::new(None), removed_registration: Mutex::new(None) }
    }
    fn receivers(&self, sink: Arc<dyn LauncherAppsPackageEventSink>) -> Arc<Receivers> {
        let mut slot = self.receivers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        slot.get_or_insert_with(|| Arc::new(Receivers {
            removed: NativeBroadcastReceiverObject::new_with_class(REMOVED_CLASS,
                Box::new(RemovedReceiver { sink: sink.clone() })),
            monitor: NativeBroadcastReceiverObject::new_with_class(MONITOR_CLASS,
                Box::new(MonitorReceiver { sink, events: PackageEvents::new() })),
        })).clone()
    }
}
impl LauncherAppsBroadcastDispatcher for LauncherAppsBroadcastAdapter {
    fn register_launcher_apps_package_monitor(&self, sink: Arc<dyn LauncherAppsPackageEventSink>)
        -> Result<(), LauncherAppsError> {
        let receivers = self.receivers(sink);
        let mut filter = IntentFilter::default();
        filter.add_action("android.intent.action.PACKAGE_REMOVED_INTERNAL");
        filter.add_data_scheme("package");
        let registered = Arc::new(activity_thread::platform_receiver_in_context(
            &self.context.application_context, &receivers.removed, Some(&self.handler))
            .map_err(LauncherAppsError::Original)?);
        let previous = self.removed_registration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(registered.clone());
        drop(previous);
        let _ = registered.register_filter(ReceiverRegistrationSpec {
            filter, package_name: self.context.package_name.clone(), feature_id: self.context.feature_id.clone(),
            receiver_id: Some(format!("{}@{}", REMOVED_CLASS, receivers.removed.identity_hash_code())),
            required_permission: None, user_id: -1, flags: 0,
        }).map_err(|error| LauncherAppsError::Original(error.into_callback_failure()))?;
        // No rollback: the first Context registration remains if the monitor's later call throws.
        self.monitor.register_object_in_context(&self.context, MONITOR_CLASS,
            &receivers.monitor, &self.handler, Some(-1), true).map_err(LauncherAppsError::Original)
    }
    fn unregister_launcher_apps_package_monitor(&self) -> Result<(), LauncherAppsError> {
        let receivers = self.receivers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().expect("watching requires the original inner receivers");
        activity_thread::platform_unregister_receiver(&self.context.application_context, &receivers.removed)
            .map_err(LauncherAppsError::Original)?;
        let retired = self.removed_registration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(retired);
        self.monitor.unregister_object_in_context(&receivers.monitor).map_err(LauncherAppsError::Original)
    }
}

struct RemovedReceiver { sink: Arc<dyn LauncherAppsPackageEventSink> }
impl NativeBroadcastReceiver for RemovedReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        let intent = &delivery.intent;
        let user = intent.extra_user_handle.unwrap_or(-10000);
        if user == -10000 {
            native_framework::native_log_output::warning_nullable(native_framework::native_log_output::SYSTEM,
                Some(&"LauncherAppsService".to_utf16_vec()),
                Some(&format!("Intent broadcast does not contain user handle: {intent}").to_utf16_vec()))?;
            return Ok(());
        }
        if intent.action.as_deref() != Some("android.intent.action.PACKAGE_REMOVED_INTERNAL") { return Ok(()); }
        let package = intent.matching_data().scheme_specific_part;
        // The received Package-owned extras retain the same per-user visibility list. Unknown
        // nonempty transports cannot be treated as an absent/all-visible list.
        let allow = if delivery.owner_payload.is_empty() { None } else {
            let payload = RemovalCodec::decode_bytes(&delivery.owner_payload).map_err(opaque)?;
            match payload.visibility_allow_list() {
                VisibilityExtra::Absent | VisibilityExtra::Null => None,
                VisibilityExtra::Values(values) => Some(values.iter().map(|value| *value as u32).collect()),
            }
        };
        if let Some(package) = package {
            if !intent.extra_replacing.unwrap_or(false) {
                self.sink.on_package_event(PackageEvent::InternalRemoved { package_name: package,
                    user_id: user as u32, replacing: false, visibility_allow_list_app_ids: allow })
                    .map_err(original)?;
            }
        }
        Ok(())
    }
}
struct MonitorReceiver { sink: Arc<dyn LauncherAppsPackageEventSink>, events: PackageEvents }
impl NativeBroadcastReceiver for MonitorReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, pending: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        if let Some(code) = self.events.receive(&delivery.intent, &Callbacks(self.sink.clone()))? {
            let mut result = pending.result();result.code = code;pending.set_result(result)?;
        }
        Ok(())
    }
}
struct Callbacks(Arc<dyn LauncherAppsPackageEventSink>);
impl Callbacks {
    fn event(&self, event: PackageEvent) -> Result<(), CallbackFailure> {
        self.0.on_package_event(event).map_err(original)
    }
}
impl PackageCallbacks for Callbacks {
    fn added(&self, state: &PackageEvents, package: &str, _: i32) -> Result<(), CallbackFailure> {
        self.event(PackageEvent::Added { package_name: package.into(), user_id: state.changing_user() as u32 })
    }
    fn update_finished(&self, _: &PackageEvents, _: &str, _: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn update_started(&self, _: &PackageEvents, _: &str, _: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn package_modified(&self, state: &PackageEvents, package: &str) -> Result<(), CallbackFailure> {
        self.event(PackageEvent::Modified { package_name: package.into(), user_id: state.changing_user() as u32 })
    }
    fn force_stop(&self, _: &PackageEvents, _: &native_framework::native_intent::Intent, _: i32, _: bool)
        -> Result<bool, CallbackFailure> { Ok(false) }
    fn some_changed(&self, _: &PackageEvents) -> Result<(), CallbackFailure> { Ok(()) }
    fn available(&self, state: &PackageEvents, packages: &[Option<String>]) -> Result<(), CallbackFailure> {
        self.event(PackageEvent::Available { package_names: names(Some(packages))?,
            user_id: state.changing_user() as u32, replacing: state.replacing() })
    }
    fn unavailable(&self, state: &PackageEvents, packages: &[Option<String>]) -> Result<(), CallbackFailure> {
        self.event(PackageEvent::Unavailable { package_names: names(Some(packages))?,
            user_id: state.changing_user() as u32, replacing: state.replacing() })
    }
    fn suspended(&self, state: &PackageEvents, packages: Option<&[Option<String>]>) -> Result<(), CallbackFailure> {
        self.event(PackageEvent::Suspended { package_names: names(packages)?, user_id: state.changing_user() as u32 })
    }
    fn unsuspended(&self, state: &PackageEvents, packages: Option<&[Option<String>]>) -> Result<(), CallbackFailure> {
        self.event(PackageEvent::Unsuspended { package_names: names(packages)?, user_id: state.changing_user() as u32 })
    }
}
