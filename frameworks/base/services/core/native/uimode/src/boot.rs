// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UiModeManagerService's phase-500 registration prefix, in original call order.
//! Configuration publication remains gated until WMS/ATMS/Twilight consumers are paired.

use crate::ui_mode::{lock, original_failure, unfinished, Result, UiModeManagerService};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeRegisteredReceiver,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_appops_framework_client::receiver_id_for_object;
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverRegistration,
    ContentUri, NativeContentObserverTransport};
use native_framework::native_context_impl::{NativeContextAlarmManager, NativeContextKeyguardManager,
    NativeContextPowerManager};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_framework::native_intent::IntentFilter;
use crate::native_power::{LowPowerModeListener, LowPowerState,
    PowerManagerInternal};
use native_framework::native_power_manager_client::PowerWakeLock;
use crate::window_manager::window_manager_local_service::WindowManagerInternal;
#[cfg(native_services_image)]
use crate::native_activity_task_manager::ActivityTaskManagerLocalServiceLease as ActivityTaskManagerInternal;
#[cfg(not(native_services_image))]
use crate::native_activity_task_manager_internal_client::ActivityTaskManagerInternal;
use native_framework::native_battery_broadcast_payload::{BatteryChangedExtras, BatteryChangedPayloadError};
use crate::native_twilight_manager_client::TwilightManager;
use std::sync::Arc;

const NIGHT_MODE_SERVICE_TYPE: i32 = 16;
const USER_ALL: i32 = -1;
const DOCK_EVENT: &str = "android.intent.action.DOCK_EVENT";
const BATTERY_CHANGED: &str = "android.intent.action.BATTERY_CHANGED";
const SETTING_RESTORED: &str = "android.os.action.SETTING_RESTORED";
const SHUTDOWN: &str = "android.intent.action.ACTION_SHUTDOWN";

#[allow(dead_code)] // Original phase-500 fields are retained for later configuration callbacks.
#[derive(Default)]
/// References retained by the original service fields and its process-lifetime registrations.
pub(in crate::ui_mode) struct BootRefs {
    keyguard: Option<NativeContextKeyguardManager>,
    power: Option<NativeContextPowerManager>,
    pub(in crate::ui_mode) wake_lock: Option<Arc<PowerWakeLock>>,
    pub(in crate::ui_mode) window_manager: Option<Arc<WindowManagerInternal>>,
    activity_task_manager: Option<ActivityTaskManagerInternal>,
    alarm: Option<NativeContextAlarmManager>,
    pub(in crate::ui_mode) power_internal: Option<Arc<PowerManagerInternal>>,
    observers: Vec<Arc<NativeContentObserverTransport>>,
    observer_registrations: Vec<ContentObserverRegistration>,
    receivers: Vec<Arc<NativeRegisteredReceiver>>,
}

struct PowerSaveListener { owner: Arc<UiModeManagerService> }
impl LowPowerModeListener for PowerSaveListener {
    fn on_low_power_mode_changed(&self, policy: LowPowerState)
        -> std::result::Result<(), CallbackFailure> {
        let _monitor = self.owner.monitor.enter();
        let mut state = lock(&self.owner.state);
        if state.power_save == policy.battery_saver_enabled { return Ok(()); }
        state.power_save = policy.battery_saver_enabled;
        let ready = state.system_ready;
        drop(state);
        if ready { self.owner.update_locked(0, 0).map_err(original_failure)?; }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum ReceiverKind { Dock, Battery, SettingsRestored, Shutdown }
struct Receiver { owner: Arc<UiModeManagerService>, kind: ReceiverKind }
impl NativeBroadcastReceiver for Receiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> std::result::Result<(), ReceiverCallbackError> {
        match self.kind {
            ReceiverKind::Dock => {
                let new_state = delivery.intent.extra_dock_state.unwrap_or(0);
                let _monitor = self.owner.monitor.enter();
                let mut state = lock(&self.owner.state);
                if state.dock_state == new_state { return Ok(()); }
                state.dock_state = new_state;
                Err(ReceiverCallbackError::Original(unfinished(
                    "UiMode dock transition setCarModeLocked/updateLocked is unfinished")))
            }
            ReceiverKind::Battery => {
                let plugged = match BatteryChangedExtras::decode(&delivery.owner_payload) {
                    Ok(extras) => extras.plugged,
                    // Intent.getIntExtra(EXTRA_PLUGGED, 0) uses zero for an absent extra.
                    Err(BatteryChangedPayloadError::ForeignFormat) => 0,
                    Err(error) => return Err(ReceiverCallbackError::Original(
                        CallbackFailure::new(error))),
                };
                let _monitor = self.owner.monitor.enter();
                lock(&self.owner.state).charging = plugged != 0;
                if lock(&self.owner.state).system_ready {
                    self.owner.update_locked(0, 0).map_err(|error|
                        ReceiverCallbackError::Original(original_failure(error)))?;
                }
                Ok(())
            }
            // SettingsProvider's original producer is not yet in the current Native path;
            // its key must not be guessed from an unrelated Intent or treated as irrelevant.
            ReceiverKind::SettingsRestored => Err(ReceiverCallbackError::Original(unfinished(
                "UiMode SETTING_RESTORED requires Intent.EXTRA_SETTING_NAME"))),
            ReceiverKind::Shutdown => {
                if lock(&self.owner.state).night_mode == 0 {
                    Err(ReceiverCallbackError::Original(unfinished(
                        "UiMode automatic-night shutdown persistence is unfinished")))
                } else { Ok(()) }
            }
        }
    }
}

impl UiModeManagerService {
    /// Executes phase-500 side effects until the still-unpaired configuration publication gate.
    pub(in crate::ui_mode) fn on_phase_500(self: &Arc<Self>) -> Result<()> {
        let _monitor = self.monitor.enter();
        // `mSystemReady=true` precedes the first Context lookup, even if that lookup throws.
        lock(&self.state).system_ready = true;
        let keyguard = self.context.keyguard_manager()?;
        lock(&self.boot).keyguard = keyguard;
        let power = self.context.power_manager()?;
        lock(&self.boot).power = power.clone();
        let wake_lock = power.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER,
            Some("UiModeManagerService PowerManager is null")))?
            .new_wake_lock(0x1a, "UiModeManager")?;
        lock(&self.boot).wake_lock = Some(Arc::new(wake_lock));
        let window_manager = WindowManagerInternal::get();
        lock(&self.boot).window_manager = window_manager;
        let activity_task_manager = ActivityTaskManagerInternal::get();
        lock(&self.boot).activity_task_manager = activity_task_manager;
        let alarm = self.context.alarm_manager()?;
        lock(&self.boot).alarm = alarm;
        let twilight = TwilightManager::get().map(Arc::new);
        if twilight.is_some() { *lock(&self.twilight) = twilight; }
        let power_internal = PowerManagerInternal::get().map(Arc::new);
        lock(&self.boot).power_internal = power_internal.clone();
        // Java dereferences the nullable LocalService in initPowerSave, not at lookup.
        let pmi = power_internal.as_ref().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER,
            Some("UiModeManagerService PowerManagerInternal is null")))?;
        let power_save = pmi.get_low_power_state(NIGHT_MODE_SERVICE_TYPE)?.battery_saver_enabled;
        lock(&self.state).power_save = power_save;
        pmi.register_low_power_mode_observer(NIGHT_MODE_SERVICE_TYPE,
            Arc::new(PowerSaveListener { owner: Arc::clone(self) }))?;
        {
            let mut state = lock(&self.state);
            state.car_mode_enabled = state.dock_state == 2;
        }
        self.register_vr_state_listener()?;
        self.register_phase_observer("ui_night_mode", 0, ObserverKind::DarkTheme)?;
        self.register_phase_observer("contrast_level", USER_ALL, ObserverKind::Contrast)?;
        self.register_phase_receiver(ReceiverKind::Dock, DOCK_EVENT)?;
        self.register_phase_receiver(ReceiverKind::Battery, BATTERY_CHANGED)?;
        self.register_phase_receiver(ReceiverKind::SettingsRestored, SETTING_RESTORED)?;
        self.register_phase_receiver(ReceiverKind::Shutdown, SHUTDOWN)?;
        self.update_configuration_locked()?;
        self.apply_configuration_externally_locked()
    }

    fn register_vr_state_listener(&self) -> Result<()> {
        // The original getService is nullable. A real VR service requires its IVrManager
        // registerListener Binder plus callback identity; never call a local placeholder.
        if native_framework::native_framework_service_manager::get_service("vrmanager")?.is_some() {
            return Err(Box::new(unfinished(
                "UiMode IVrManager.registerListener non-null branch is unfinished")));
        }
        Ok(())
    }

    fn register_phase_observer(self: &Arc<Self>, key: &str, user: i32,
        kind: ObserverKind) -> Result<()> {
        let owner = Arc::clone(self);
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::new(&self.handler),
            Arc::new(move |_| match kind {
                ObserverKind::DarkTheme => owner.update_system_properties()
                    .map_err(original_failure),
                ObserverKind::Contrast => owner.on_contrast_setting_changed(),
            })).map_err(native_framework::native_content_runtime::ContentError::into_callback_failure)?;
        lock(&self.boot).observers.push(Arc::clone(&observer));
        let uri = ContentUri::parse(format!("content://settings/secure/{key}"))?;
        let registration = self.context.content_resolver()?.register_content_observer(
            native_framework::native_content_adapter::framework_content_service()?, &uri, false, observer,
            user, self.context.application_target_sdk()?)?;
        if let Some(registration) = registration {
            lock(&self.boot).observer_registrations.push(registration);
        }
        Ok(())
    }

    fn register_phase_receiver(self: &Arc<Self>, kind: ReceiverKind,
        action: &str) -> Result<()> {
        let class = match kind {
            ReceiverKind::Dock => "com.android.server.UiModeManagerService.mDockModeReceiver",
            ReceiverKind::Battery => "com.android.server.UiModeManagerService.mBatteryReceiver",
            ReceiverKind::SettingsRestored => "com.android.server.UiModeManagerService.mSettingsRestored",
            ReceiverKind::Shutdown => "com.android.server.UiModeManagerService.mOnShutdown",
        };
        let object = NativeBroadcastReceiverObject::new(Box::new(Receiver {
            owner: Arc::clone(self), kind,
        }));
        let receiver_id = receiver_id_for_object(class, object.identity_hash_code());
        let receiver = Arc::new(self.system_thread.broadcast_receiver_in_context(
            &self.context, &object, None)?);
        // LoadedApk retains the dispatcher before AMS registration. Keep it on partial failure.
        lock(&self.boot).receivers.push(Arc::clone(&receiver));
        let mut filter = IntentFilter::default();
        filter.add_action(action);
        let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter, package_name: self.context.package_name(), feature_id: None,
            receiver_id: Some(receiver_id), required_permission: None,
            user_id: i32::try_from(self.context.user_id())?, flags: 0,
        })?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum ObserverKind { DarkTheme, Contrast }
