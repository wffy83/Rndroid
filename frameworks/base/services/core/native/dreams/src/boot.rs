// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DreamManagerService's phase-600 prefix and its process-lifetime callback registrations.
use crate::native_dream_manager_service::{lock, DreamManagerService, Result};
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeRegisteredReceiver, ReceiverCallbackError,
    ReceiverRegistrationSpec, ContextReceiverError,
};
use native_framework::native_appops_framework_client::receiver_id_for_object;
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverRegistration, ContentUri,
    NativeContentObserverTransport,
};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_framework::native_intent::IntentFilter;
use std::sync::Arc;

const USER_ALL: i32 = -1;
const USER_CURRENT: i32 = -2;
const USER_SWITCHED: &str = "android.intent.action.USER_SWITCHED";
const DOCK_EVENT: &str = "android.intent.action.DOCK_EVENT";
const CHARGING: &str = "android.os.action.CHARGING";
const DISCHARGING: &str = "android.os.action.DISCHARGING";

#[derive(Default)]
pub(in crate::native_dream_manager_service) struct BootRegistrations {
    // Original fields/LoadedApk hold these identities after partial startup failure too. No
    // failure path rolls earlier registrations back or unregisters a process-lifetime callback.
    receivers: Vec<Arc<NativeRegisteredReceiver>>,
    observers: Vec<Arc<NativeContentObserverTransport>>,
    registrations: Vec<ContentObserverRegistration>,
}

enum ReceiverKind { User, Dock, Charging }
struct Receiver { owner: Arc<DreamManagerService>, kind: ReceiverKind }
impl NativeBroadcastReceiver for Receiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> std::result::Result<(), ReceiverCallbackError> {
        match self.kind {
            ReceiverKind::User => {
                self.owner.write_pulse_gesture_enabled()?;
                let _monitor = self.owner.monitor.enter();
                self.owner.stop_dream(false, "user switched")
                    .map_err(|error| match error.downcast::<CallbackFailure>() {
                        Ok(failure) => ReceiverCallbackError::Original(*failure),
                        Err(error) => ReceiverCallbackError::Original(CallbackFailure::from_boxed(error)),
                    })?;
            }
            ReceiverKind::Dock => {
                if delivery.intent.action.as_deref() == Some(DOCK_EVENT) {
                    lock(&self.owner.state).is_docked = delivery.intent.extra_dock_state.unwrap_or(0) != 0;
                }
            }
            ReceiverKind::Charging => {
                lock(&self.owner.state).is_charging = delivery.intent.action.as_deref() == Some(CHARGING);
            }
        }
        Ok(())
    }
}

impl DreamManagerService {
    pub(in crate::native_dream_manager_service) fn on_phase_600(self: &Arc<Self>) -> Result<()> {
        if native_framework::native_runtime_abi::boot_runtime_abi_facts()?.is_debuggable() {
            native_framework::native_system_properties_callbacks::add_change_runnable(
                Arc::new(PropertiesChanged(Arc::clone(self))))?;
        }
        self.register_boot_receiver(ReceiverKind::User, &[USER_SWITCHED], true,
            "com.android.server.dreams.DreamManagerService$4")?;
        let owner = Arc::clone(self);
        let doze = NativeContentObserverTransport::new_fallible_direct_original(
            allocate_content_observer_id(), Arc::new(move |_| owner.write_pulse_gesture_enabled()))
            .map_err(|error| error.into_callback_failure())?;
        lock(&self.boot_registrations).observers.push(doze.clone());
        self.register_boot_observer("doze_double_tap_gesture", doze)?;
        self.write_pulse_gesture_enabled()?;

        if self.dismiss_on_activity {
            // The current reference phone resource is false. Do not invent a local ATMS
            // interceptor or treat a true resource as successful registration.
            return Err(Box::new(BootDiagnostic(
                "DreamManager phase600 ActivityStartInterceptor true branch is unfinished".to_owned())));
        }
        self.register_boot_receiver(ReceiverKind::Dock, &[DOCK_EVENT], false,
            "com.android.server.dreams.DreamManagerService$3")?;
        self.register_boot_receiver(ReceiverKind::Charging, &[CHARGING, DISCHARGING], false,
            "com.android.server.dreams.DreamManagerService$2")?;

        // The replacement SettingsObserver is constructed here, after both receiver calls,
        // and all three URI registrations reuse its one Binder and original FgThread Handler.
        let owner = Arc::clone(self);
        let settings = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::new(&self.settings_handler),
            Arc::new(move |_| {
                let _monitor = owner.monitor.enter();
                owner.update_when_to_dream_settings()
            })).map_err(|error| error.into_callback_failure())?;
        lock(&self.boot_registrations).observers.push(settings.clone());
        for key in ["screensaver_activate_on_sleep", "screensaver_activate_on_dock", "screensaver_enabled"] {
            self.register_boot_observer(key, settings.clone())?;
        }
        let battery = self.context.battery_manager()?.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("DreamManagerService BatteryManager is null")))?;
        let charging = battery.is_charging().map_err(binder_failure)?;
        lock(&self.state).is_charging = charging;
        self.update_when_to_dream_settings()?;
        Ok(())
    }

    fn register_boot_receiver(self: &Arc<Self>, kind: ReceiverKind, actions: &[&str],
        foreground: bool, class_name: &str) -> Result<()> {
        let object = NativeBroadcastReceiverObject::new(Box::new(Receiver { owner: Arc::clone(self), kind }));
        let receiver_id = receiver_id_for_object(class_name, object.identity_hash_code());
        let receiver = Arc::new(self.system_thread.broadcast_receiver_in_context(
            &self.context, &object, foreground.then_some(&self.handler)).map_err(receiver_failure)?);
        // LoadedApk retains the dispatcher before the AMS call. Keep the same facade on failure.
        lock(&self.boot_registrations).receivers.push(receiver.clone());
        let mut filter = IntentFilter::default();
        for action in actions { filter.add_action(*action); }
        let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter, package_name: self.context.package_name(), feature_id: None,
            receiver_id: Some(receiver_id), required_permission: None,
            user_id: i32::try_from(self.context.user_id())?, flags: 0,
        }).map_err(receiver_failure)?;
        // Original registerReceiver ignores the returned sticky; delivery uses its Handler.
        Ok(())
    }

    fn register_boot_observer(&self, key: &str, transport: Arc<NativeContentObserverTransport>) -> Result<()> {
        let resolver = self.context.content_resolver()?;
        let uri = ContentUri::parse(format!("content://settings/secure/{key}"))
            .map_err(|error| error.into_callback_failure())?;
        let registration = resolver.register_content_observer(
            native_framework::native_content_adapter::framework_content_service()?, &uri, false, transport,
            USER_ALL, self.context.application_target_sdk()?)
            .map_err(|error| error.into_callback_failure())?;
        if let Some(registration) = registration {
            lock(&self.boot_registrations).registrations.push(registration);
        }
        Ok(())
    }

    fn update_when_to_dream_settings(&self) -> std::result::Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let charge = self.settings.secure_for_user("screensaver_activate_on_sleep",
            i32::from(self.charge_default), USER_CURRENT)? != 0;
        let dock = self.settings.secure_for_user("screensaver_activate_on_dock",
            i32::from(self.dock_default), USER_CURRENT)? != 0;
        lock(&self.state).when_to_dream = (if charge { 2 } else { 0 }) + (if dock { 1 } else { 0 });
        let enabled = self.settings.secure_for_user("screensaver_enabled",
            i32::from(self.enabled_default), USER_CURRENT)? != 0;
        lock(&self.state).dreams_enabled = enabled;
        Ok(())
    }

    fn write_pulse_gesture_enabled(&self) -> std::result::Result<(), CallbackFailure> {
        let user = native_framework::native_activity_manager_framework_client::current_user_id().map_err(binder_failure)?;
        let enabled = self.validated_doze_component_for_user(user)?.is_some();
        let input = crate::native_input_configuration::get_input_manager_internal()
            .ok_or_else(|| binder_failure(binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("DreamManager InputManagerInternal is null"))))?;
        input.set_pulse_gesture_enabled(enabled)
    }
}

pub(in crate::native_dream_manager_service) fn binder_failure(status: binder::Status) -> CallbackFailure {
    match native_framework::native_binder_death::proxy::into_uncaught_exception(status) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(status) => CallbackFailure::new(status),
    }
}

fn receiver_failure(error: ContextReceiverError) -> Box<dyn std::error::Error + Send + Sync> {
    match error {
        ContextReceiverError::Original(original) => Box::new(original),
        ContextReceiverError::Framework(status) => Box::new(binder_failure(status)),
        ContextReceiverError::Native(message) => Box::new(BootDiagnostic(message)),
    }
}

#[derive(Debug)]
pub(in crate::native_dream_manager_service) struct BootDiagnostic(pub(in crate::native_dream_manager_service) String);
impl std::fmt::Display for BootDiagnostic {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(&self.0)
    }
}
impl std::error::Error for BootDiagnostic {}

/// owner / registration / original process-lifetime Dream callback / process exit.
struct PropertiesChanged(Arc<DreamManagerService>);
unsafe impl native_framework::native_system_properties_callbacks::ChangeRunnable for PropertiesChanged {
    fn run(&self) -> std::result::Result<(), CallbackFailure> {
        let _monitor = self.0.monitor.enter();
        let name = lock(&self.0.state).current.as_ref().map(|dream| dream.name.clone());
        let Some(name) = name else { return Ok(()); };
        let user = native_framework::native_activity_manager_framework_client::current_user_id()
            .map_err(binder_failure)?;
        if self.0.doze_component_for_user(user)?.as_ref() != Some(&name) {
            self.0.power.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
                .wake_up(native_framework::native_handler_runtime::uptime_millis() as i64,
                    0, "android.server.dreams:SYSPROP").map_err(binder_failure)?;
        }
        Ok(())
    }
}
