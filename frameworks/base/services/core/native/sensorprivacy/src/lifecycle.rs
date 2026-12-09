// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original constructor registration order and lifecycle. Construction and boot callbacks do
//! not imply completion of reminder UI, public toggles or the normal host's preceding services.
use super::{LocalService, Result, SensorPrivacyService};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeRegisteredReceiver, NativeSystemActivityThread, ReceiverRegistrationSpec};
use native_framework::native_appops_framework_client::{OperationEvent, OperationListener};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverChange,
    ContentObserverRegistration, NativeContentObserverTransport};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_framework::native_intent::IntentFilter;
use crate::native_system_service::{SystemService, TargetUser};
use std::sync::{Arc, Mutex, atomic::Ordering};

const DISABLE: &str = "com.android.server.sensorprivacy.SensorPrivacyService.action.disable_sensor_privacy";
const SHUTDOWN: &str = "android.intent.action.ACTION_SHUTDOWN";
const USER_NULL: i32 = -10_000;

pub struct SensorPrivacyLifecycle {
    owner: Arc<SensorPrivacyService>,
    binder: binder::SpIBinder,
    _receivers: [NativeRegisteredReceiver; 2],
    local: Mutex<Option<Arc<LocalService>>>,
    settings_observer: Mutex<Option<ContentObserverRegistration>>,
    camera_light: Mutex<Option<super::camera_light::CameraPrivacyLightController>>,
    keyguard: Mutex<Option<native_framework::native_context_impl::NativeContextKeyguardManager>>,
    call_state: Mutex<Option<super::call_state::CallStateHelper>>,
}
impl SensorPrivacyLifecycle {
    pub fn new(thread: &NativeSystemActivityThread,
        packages: crate::native_package_service::PackageSnapshotAuthority,
        users: crate::native_user_client::UserSnapshotAuthority,
        settings: native_framework::native_content_settings_client::NativeSensorPrivacySettingsClient) -> Result<Self> {
        let owner = SensorPrivacyService::unpublished(thread.application_context(), packages,
            users, settings)?;
        let target = owner.clone();
        // Same listener identity for both registrations, same Context/main mH executor for
        // noted, direct dispatch for started. No service-local executor or replay is added.
        let listener = OperationListener::new(move |event| target.on_op_noted(event).map_err(|error| {
            match error.downcast::<binder::Status>() {
                Ok(status) => *status,
                Err(error) => {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "SensorPrivacyService",
                        &format!("SensorPrivacy callback failed: {error}"));
                    binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
                }
            }
        }));
        let ops = [27, 100, 26, 101, 121];
        owner.app_ops_manager.start_watching_noted_on_handler(&ops, &thread.main_thread_handler(), &listener)?;
        owner.app_ops_manager.start_watching_started(&ops, &listener)?;

        let register = |shutdown| -> Result<NativeRegisteredReceiver> {
            let mut filter = IntentFilter::default();
            filter.add_action(if shutdown { SHUTDOWN } else { DISABLE });
            let (receiver, _) = thread.register_receiver(Some(Box::new(Receiver {
                owner: owner.clone(), shutdown,
            })), ReceiverRegistrationSpec {
                filter, package_name: owner.context.package_name(), feature_id: None,
                receiver_id: None, required_permission: if shutdown { None } else { Some(super::MANAGE.into()) },
                user_id: owner.context.user_id() as i32, flags: if shutdown { 0 } else { 2 },
            })?;
            receiver.ok_or_else(|| "SensorPrivacy receiver registration omitted its handle".into())
        };
        // Context ignores the returned sticky Intent; LoadedApk/AMS retain and schedule any
        // matching sticky delivery on the existing main Handler, including during construction.
        let receivers = [register(false)?, register(true)?];
        owner.register_user_restrictions_listener();
        let target = owner.clone();
        owner.state.set_all_sensor_privacy_listener(owner.listeners.handler(),
            Arc::new(move |enabled| target.notify_all_sensor_privacy_listeners(enabled)))?;
        let target = owner.clone();
        owner.state.set_sensor_privacy_listener(owner.listeners.handler(), Arc::new(move |key, value| {
            target.handle_toggle_changed(key.user_id, key.toggle_type, key.sensor, value.enabled())
        }))?;
        let binder = owner.clone().into_unpublished_binder();
        Ok(Self { owner, binder, _receivers: receivers, local: Mutex::new(None),
            settings_observer: Mutex::new(None), camera_light: Mutex::new(None),
            keyguard: Mutex::new(None), call_state: Mutex::new(None) })
    }
    pub fn local_service(&self) -> Option<Arc<LocalService>> {
        self.local.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }
}
impl SystemService for SensorPrivacyLifecycle {
    fn name(&self) -> &'static str { "com.android.server.sensorprivacy.SensorPrivacyService" }
    fn on_start(&self) -> std::result::Result<(), String> {
        native_framework::native_framework_service_manager::add_service("sensor_privacy", self.binder.clone())
            .map_err(|error| error.to_string())?;
        // Original order: mSensorPrivacyManagerInternal is assigned after Binder publication,
        // then that same object is published to the process LocalServices registry. Retain the
        // field even if duplicate registration throws, preserving the original partial state.
        let local = self.owner.unpublished_local_service();
        *self.local.lock().unwrap_or_else(|error| error.into_inner()) = Some(local.clone());
        super::local_service::publish(local).map_err(|error| error.to_string())
    }
    fn on_boot_phase(&self, phase: i32) -> std::result::Result<(), String> {
        if phase == 500 {
            // Original assignments are sequential, not an all-or-nothing readiness batch.
            // A later registration failure retains earlier Context/cache and field effects.
            let keyguard = self.owner.context.keyguard_manager().map_err(|error| error.to_string())?;
            let previous = std::mem::replace(&mut *self.keyguard.lock()
                .unwrap_or_else(|error| error.into_inner()), keyguard);
            drop(previous);
            let call_state = super::call_state::CallStateHelper::register(self.owner.clone())
                .map_err(|error| error.to_string())?;
            let previous = self.call_state.lock().unwrap_or_else(|error| error.into_inner()).replace(call_state);
            drop(previous);
            let registration = self.owner.register_settings_observer()
                .map_err(|error| error.to_string())?;
            *self.settings_observer.lock().unwrap_or_else(|error| error.into_inner()) = registration;
        }
        if phase == 550 {
            let controller = super::camera_light::CameraPrivacyLightController::new(&self.owner.context)
                .map_err(|error| error.to_string())?;
            *self.camera_light.lock().unwrap_or_else(|error| error.into_inner()) = Some(controller);
        }
        if phase == 500 || phase == 550 {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "SensorPrivacyService",
                &format!("NATIVE INCOMPLETE: phase {phase}; normal host prerequisites, reminder UI and public toggle paths remain incomplete"));
        }
        Ok(())
    }
    fn on_user_starting(&self, user: &TargetUser) -> std::result::Result<(), String> {
        if self.owner.current_user.load(Ordering::Relaxed) == USER_NULL {
            let user = user.user_id() as i32;
            self.owner.current_user.store(user, Ordering::Relaxed);
            self.owner.user_switching(USER_NULL, user).map_err(|error| error.to_string())?;
        }
        Ok(())
    }
    fn on_user_switching(&self, from: Option<&TargetUser>, to: &TargetUser) -> std::result::Result<(), String> {
        let from = from.ok_or("SensorPrivacy switching from null TargetUser")?.user_id() as i32;
        let to = to.user_id() as i32;
        self.owner.current_user.store(to, Ordering::Relaxed);
        self.owner.user_switching(from, to).map_err(|error| error.to_string())
    }
}

struct Receiver { owner: Arc<SensorPrivacyService>, shutdown: bool }
impl NativeBroadcastReceiver for Receiver {
    fn on_receive(&mut self, _: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        if self.shutdown { return self.owner.log_shutdown_state().map_err(|error| error.to_string().into()); }
        // Authorized diagnostic boundary, not a successful toggle or an alternative policy.
        Err("CORE DIAGNOSTIC: SensorPrivacy disable-toggle receiver is not implemented".into())
    }
}

impl SensorPrivacyService {
    fn register_settings_observer(self: &Arc<Self>) -> Result<Option<ContentObserverRegistration>> {
        // ContentObserver(mHandler), not FgThread's shared Handler or the main Handler.
        let executor = HandlerExecutor::new(&self.listeners.handler());
        let owner = self.clone();
        let observer = NativeContentObserverTransport::new(allocate_content_observer_id(), None,
            Arc::new(move |change: ContentObserverChange| {
                let owner = owner.clone();
                // The original transport posts once per delivery; the base onChange overload
                // calls onChange(boolean) once per URI, including duplicates, in array order.
                // Handler.post(false) after queue shutdown is ignored by ContentObserver.
                let _ = executor.execute_fallible(move || {
                    for _uri in change.uris {
                        let result = (|| {
                            let enabled = owner.is_combined_toggle_sensor_privacy_enabled(1)?;
                            owner.set_global_restriction(1, enabled)
                        })();
                        result.map_err(observer_failure)?;
                    }
                    Ok(())
                });
            }))?;
        let service = native_framework::native_content_adapter::framework_content_service()?;
        self.settings.register_explicit_user_interaction_audio_observer(service, observer,
            self.context.user_id() as i32, self.context.application_target_sdk()?)
            .map_err(Into::into)
    }

    fn on_op_noted(&self, event: &OperationEvent<'_>) -> Result<()> {
        // OP_FLAGS_ALL_TRUSTED = SELF | UNTRUSTED_PROXY | TRUSTED_PROXIED (1|4|8).
        if event.flags & 13 == 0 || event.mode != 1 { return Ok(()); }
        let sensor = match event.code { 27 | 100 | 121 => 1, 26 | 101 => 2, _ => return Ok(()) };
        let _identity = BinderCallingIdentity::clear();
        if !self.is_combined_toggle_sensor_privacy_enabled(sensor)? || event.uid == 1000 { return Ok(()); }
        Err("CORE DIAGNOSTIC: SensorPrivacy sensor-use reminder path is not implemented".into())
    }
    fn handle_toggle_changed(&self, user: i32, toggle: i32, sensor: i32, enabled: bool) -> Result<()> {
        let local = self.local.lock().unwrap_or_else(|error| error.into_inner()).upgrade()
            .ok_or("SensorPrivacy local service is null before onStart")?;
        local.dispatch(user, sensor, enabled)?;
        if user == self.current_user.load(Ordering::Relaxed) {
            self.set_global_restriction(sensor, self.is_combined_toggle_sensor_privacy_enabled(sensor)?)?;
        }
        // Keep the original second read, not an atomic snapshot spanning the restriction call.
        if user != self.current_user.load(Ordering::Relaxed) { return Ok(()); }
        self.notify_toggle_sensor_privacy_listeners(toggle, sensor, enabled)?;
        let activity = self.context.context_string_classified(super::r::CONFIG_SENSORSTATECHANGEDACTIVITY)?;
        if activity.is_empty() { return Ok(()); }
        Err("CORE DIAGNOSTIC: SensorPrivacy state-changed activity launch is not implemented".into())
    }
    fn user_switching(&self, from: i32, to: i32) -> Result<()> {
        // Two separate atomic controller reads, SW then HW; no lock spanning notifications.
        let read = |toggle| self.state.atomic(|| [
            self.is_toggle_enabled_internal(from, toggle, 1),
            self.is_toggle_enabled_internal(from, toggle, 2),
            self.is_toggle_enabled_internal(to, toggle, 1),
            self.is_toggle_enabled_internal(to, toggle, 2),
        ]);
        let sw = read(1);
        let hw = read(2);
        for (index, sensor) in [(0, 1), (1, 2)] {
            if from == USER_NULL || sw[index] != sw[index + 2] || hw[index] != hw[index + 2] {
                self.handle_toggle_changed(to, 1, sensor, sw[index + 2])?;
                self.handle_toggle_changed(to, 2, sensor, hw[index + 2])?;
                self.set_global_restriction(sensor, sw[index + 2] || hw[index + 2])?;
            }
        }
        Ok(())
    }
}

pub(super) fn observer_failure(error: super::Failure) -> CallbackFailure {
    // Keep source-captured permission/Binder exceptions printable at the FgThread boundary.
    // Other existing owner errors stay owned and explicit, never converted into success.
    match error.downcast::<binder::Status>() {
        Ok(status) => match native_framework::native_binder_death::proxy::into_uncaught_exception(*status) {
            Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
            Err(status) => CallbackFailure::new(status),
        },
        Err(error) => CallbackFailure::from_boxed(error),
    }
}
