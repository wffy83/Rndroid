// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceIdleController's original instance fields assigned before the tracker phase500 slot.
//! This is the constructor/assignment prefix, not a second allowlist authority or a ready
//! receipt. The owning Runtime retains this state on both success and an escaping failure.

#[cfg(native_services_image)]
use crate::native_activity_task_manager::ActivityTaskManagerLocalServiceLease;
#[cfg(not(native_services_image))]
type ActivityTaskManagerLocalServiceLease = LocalService;
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use crate::native_power as power_manager_internal;
#[cfg(not(native_services_image))]
use crate::native_power_manager_internal_client as power_manager_internal;
#[cfg(target_os = "android")]
use native_framework::native_intent;
#[cfg(target_os = "android")]
use native_framework::native_location_request;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use crate::native_device_idle::{AnyMotionDeviceIdleCallback, DeviceIdleResourceIds,
    NativeAnyMotionDetector, NativeDeviceIdleInjector};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAlarmManager, NativeContextPowerManager};
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_framework::native_local_services::LocalService;
use native_power_manager_client::PowerWakeLock;
use native_sensor_manager_reference::SensorReference;
use native_framework::native_system_sensor_manager::ContextSensorManager;
use std::sync::{Arc, Mutex};

/// The original DeviceIdleController.mScreenObserver object. Host only adapts this to the
/// existing ATMI ScreenObserver table; neither registration nor delivery adds a queue.
pub trait DeviceIdleScreenObserver: Send + Sync {
    /// Original no-op callback.
    fn on_awake_state_changed(&self, awake: bool) -> Result<(), CallbackFailure>;
    /// Original DeviceIdle.this callback, with its actual failure retained.
    fn on_keyguard_state_changed(&self, showing: bool) -> Result<(), CallbackFailure>;
}
type RegisterScreen = dyn Fn(&ActivityTaskManagerLocalServiceLease, Arc<dyn DeviceIdleScreenObserver>)
    -> Result<(), CallbackFailure> + Send + Sync;
type SetActivityLists = dyn Fn(&ActivityManagerInternal, &[i32], &[i32])
    -> Result<(), CallbackFailure> + Send + Sync;
type SetPowerList = dyn Fn(&power_manager_internal::PowerManagerInternal, &[i32])
    -> Result<(), CallbackFailure> + Send + Sync;
type PassTrackerLists = dyn Fn(&[i32], &[i32], &[i32])
    -> Result<(), CallbackFailure> + Send + Sync;

/// Original fields supplied by construction; no phase500 query is performed by this input.
/// The host invokes the tracker constructor/publication before `new`, as in the original
/// DeviceIdleController constructor. The Injector itself was created before that constructor.
pub struct DeviceIdleSystemServicesConstruction {
    /// SystemService.getContext: original tracker/receiver/resource Context.
    pub context: NativeApplicationContext,
    /// Distinct original Injector attribution Context and its separate manager caches.
    pub injector: Arc<NativeDeviceIdleInjector>,
    /// DeviceIdle's original Handler on the already-existing AppSchedulingModuleThread Looper.
    pub handler: Handler,
    /// AppSchedulingModuleThread.getExecutor singleton, distinct from DeviceIdle's MyHandler.
    pub app_scheduling_executor: HandlerExecutor,
    /// That singleton executor's original Handler, for the existing Telephony Executor ABI.
    pub app_scheduling_executor_handler: Handler,
    /// Same tracker owner; invoked only at the original locked slot after the prefix below.
    pub tracker_system_services_ready: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>,
    /// IDs from the actual framework-res internal R inventory, not selected default values.
    pub resource_ids: DeviceIdleResourceIds,
    /// Same already-running system ActivityThread; receiver registration defaults to the
    /// original Context's main Handler, not DeviceIdle's AppScheduling Handler.
    pub system_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
    /// Same process-shared DeviceConfig client, selected to SystemService.getContext.
    pub device_config: native_device_config_system_server::SystemServerDeviceConfig,
    /// Thin call edges to the same selected LocalServices; these own no DeviceIdle state.
    pub register_screen_observer: Arc<RegisterScreen>,
    /// Original AMI.setDeviceIdleWhitelist call on the retained ActivityManager local owner.
    pub set_activity_allowlists: Arc<SetActivityLists>,
    /// Original PowerManagerInternal.setDeviceIdleWhitelist on the retained Power local owner.
    pub set_power_allowlist: Arc<SetPowerList>,
    /// Original passWhiteListsToForceAppStandbyTrackerLocked on this same tracker instance.
    pub pass_tracker_allowlists: Arc<PassTrackerLists>,
}

#[derive(Debug)]
struct TvConstraintOwnerMissing;
impl std::fmt::Display for TvConstraintOwnerMissing {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("DeviceIdle TvConstraintController constructor/start is not implemented")
    }
}
impl std::error::Error for TvConstraintOwnerMissing {}

/// Exact instance field retention, including assignments preceding a later failure. Queries
/// and callback-capable calls never run while its additional non-reentrant Rust lock is held.
#[cfg(native_services_image)]
use crate::native_alarm::NativeAlarmManagerInternal as AlarmLocalService;
#[cfg(not(native_services_image))]
use crate::native_alarm_manager_internal_client::AlarmManagerInternal as AlarmLocalService;

#[derive(Default)]
struct Fields {
    alarm_manager: Option<NativeContextAlarmManager>,
    local_alarm_manager: Option<Arc<AlarmLocalService>>,
    battery_stats: Option<Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>>,
    // Share the originally selected local handle, so cross-owner calls do not hold Fields'
    // non-reentrant Mutex. Arc leases neither re-query the registry nor copy service authority.
    local_activity_manager: Option<Arc<ActivityManagerInternal>>,
    local_activity_task_manager: Option<Arc<ActivityTaskManagerLocalServiceLease>>,
    package_manager_internal: Option<native_package_manager_internal_client::PackageManagerInternal>,
    local_power_manager: Option<Arc<power_manager_internal::PowerManagerInternal>>,
    power_manager: Option<NativeContextPowerManager>,
    active_idle_wake_lock: Option<Arc<PowerWakeLock>>,
    going_idle_wake_lock: Option<Arc<PowerWakeLock>>,
    // asInterface(null) remains null. A non-null handle retains the declared interface's
    // original Binder; no descriptor query, driver call or readiness check is added here.
    network_policy_manager: Option<binder::SpIBinder>,
    network_policy_manager_internal: Option<LocalService>,
    sensor_manager: Option<ContextSensorManager>,
    motion_sensor: Option<SensorReference>,
    location_request: Option<native_location_request::LocationRequest>,
    any_motion_detector: Option<NativeAnyMotionDetector>,
    idle_intent: Option<native_intent::Intent>,
    light_idle_intent: Option<native_intent::Intent>,
    allowlist_intent: Option<native_intent::Intent>,
    temp_allowlist_intent: Option<native_intent::Intent>,
    // One original toBundle projection is shared by all four instance option fields.
    delivery_options: Option<Arc<native_broadcast_options::Snapshot>>,
    receiver: Option<Arc<native_framework::native_activity_thread_runtime::NativeRegisteredReceiver>>,
    interactivity_receiver: Option<Arc<native_framework::native_activity_thread_runtime::NativeRegisteredReceiver>>,
    emergency_listener: Option<native_telephony_callback::TelephonyCallback>,
}

pub(in crate::native_device_idle) struct SystemServicesFields {
    construction: DeviceIdleSystemServicesConstruction,
    location_prefetch_enabled: bool,
    use_motion_sensor: bool,
    fields: Mutex<Fields>,
}

// Capture the actual original NPE at the known source dereference, not from Display text.
pub(in crate::native_device_idle) fn null_dereference() -> CallbackFailure {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        java_error: false, thread_death: false, runtime_exception: true, unknown_host: false, dead_system: false,
    };
    static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..READOUT };
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let trace = unsafe { native_stack_trace_capture() };
    let text = native_throwable_text_abi::Description::utf8("java.lang.NullPointerException", None);
    let readout = if text.code() == 0 { &READOUT } else { &INCOMPLETE };
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(text, trace),
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    crate::native_device_idle::injector::status_failure(binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER, None::<&str>).with_local_exception(original))
}

impl SystemServicesFields {
    pub(in crate::native_device_idle) fn new(construction: DeviceIdleSystemServicesConstruction)
        -> Result<Self, CallbackFailure> {
        // Original constructor reads these only after its tracker construction/publication.
        let location_prefetch_enabled = construction.injector
            .is_location_prefetch_enabled(construction.resource_ids)?;
        let use_motion_sensor = construction.injector.use_motion_sensor(construction.resource_ids)?;
        Ok(Self { construction, location_prefetch_enabled, use_motion_sensor,
            fields: Mutex::new(Fields::default()) })
    }

    /// Caller retains DeviceIdleController.this throughout this original phase500 prefix.
    /// The tracker is not called early, and no end-of-phase readiness bit is set here.
    pub(in crate::native_device_idle) fn run_before_tracker(&self,
        any_motion_callback: Arc<dyn AnyMotionDeviceIdleCallback>) -> Result<(), CallbackFailure> {
        let injector = &self.construction.injector;
        let alarm = injector.alarm_manager()?;
        self.lock().alarm_manager = alarm;
        #[cfg(native_services_image)]
        let alarm = AlarmLocalService::get();
        #[cfg(not(native_services_image))]
        let alarm = AlarmLocalService::get().map(Arc::new);
        self.lock().local_alarm_manager = alarm;
        let battery_stats = crate::native_battery_stats_device_idle::BatteryStatsServiceClient::get_service()
            .map_err(crate::native_battery_stats_device_idle::alarm_failure_into_callback)?;
        self.lock().battery_stats = battery_stats;
        self.lock().local_activity_manager = ActivityManagerInternal::get().map(Arc::new);
        #[cfg(native_services_image)]
        let activity_task_manager = ActivityTaskManagerLocalServiceLease::get();
        #[cfg(not(native_services_image))]
        let activity_task_manager = LocalService::get("com.android.server.wm.ActivityTaskManagerInternal");
        self.lock().local_activity_task_manager = activity_task_manager.map(Arc::new);
        self.lock().package_manager_internal =
            native_package_manager_internal_client::PackageManagerInternal::get();
        self.lock().local_power_manager = power_manager_internal::PowerManagerInternal::get().map(Arc::new);
        let power = injector.power_manager()?;
        self.lock().power_manager = power.clone();
        // Both arguments are constant/evaluated before the original first receiver dereference.
        let active_lock = Arc::new(power.as_ref().ok_or_else(null_dereference)?
            .new_wake_lock(1, "deviceidle_maint").map_err(crate::native_device_idle::injector::status_failure)?);
        self.lock().active_idle_wake_lock = Some(active_lock.clone());
        active_lock.set_reference_counted(false);
        let going_lock = Arc::new(power.as_ref().expect("first dereference selected non-null PowerManager")
            .new_wake_lock(1, "deviceidle_going_idle").map_err(crate::native_device_idle::injector::status_failure)?);
        self.lock().going_idle_wake_lock = Some(going_lock.clone());
        going_lock.set_reference_counted(true);
        let policy = native_framework_service_manager::get_service("netpolicy")
            .map_err(CallbackFailure::new)?;
        self.lock().network_policy_manager = policy;
        self.lock().network_policy_manager_internal = LocalService::get("com.android.server.net.NetworkPolicyManagerInternal");
        let sensors = injector.sensor_manager()?;
        self.lock().sensor_manager = Some(sensors.clone());
        if self.use_motion_sensor {
            let motion = injector.motion_sensor(self.construction.resource_ids)?;
            self.lock().motion_sensor = motion;
        }
        if self.location_prefetch_enabled {
            self.lock().location_request = Some(native_location_request::LocationRequest::single_high_accuracy());
        }
        // Evaluate the original argument lookup before entering Injector's feature query.
        // This private LocalService class is not the published DeviceIdleInternal key and
        // the Injector does not dereference the nullable parameter.
        let _constraint_local_service = LocalService::get("com.android.server.DeviceIdleController$LocalService");
        // Original Injector queries PackageManager and the real feature, not a product-name
        // approximation. A true branch remains explicit until its original TV owner is admitted.
        let package = injector.context().package_manager().map_err(crate::native_device_idle::injector::status_failure)?;
        let leanback = package.as_ref().ok_or_else(null_dereference)?
            .has_system_feature(Some("android.software.leanback_only"), 0)
            .map_err(crate::native_device_idle::injector::status_failure)?;
        if leanback { return Err(CallbackFailure::new(TvConstraintOwnerMissing)); }
        // This resource comes from SystemService.getContext, not the Injector's new Context.
        let angle = self.construction.context.context_integer_classified(
            self.construction.resource_ids.threshold_angle).map_err(crate::native_device_idle::injector::resource_failure)? as f32 / 100.0_f32;
        // Original getAnyMotionDetector evaluates getPowerManager inside the Injector only
        // after the angle read, then constructs the original inactive detector.
        let power = injector.power_manager()?;
        let detector = NativeAnyMotionDetector::new(power.as_ref().ok_or_else(null_dereference)?,
            self.construction.handler.clone(), (*sensors).clone(), any_motion_callback, angle)
            .map_err(crate::native_device_idle::injector::status_failure)?;
        self.lock().any_motion_detector = Some(detector);
        Ok(())
    }

    pub(in crate::native_device_idle) fn run_tracker(&self) -> Result<(), CallbackFailure> {
        (self.construction.tracker_system_services_ready)()
    }

    pub(in crate::native_device_idle) fn context(&self) -> &NativeApplicationContext { &self.construction.context }
    pub(in crate::native_device_idle) fn package_manager_internal(&self)
        -> Option<native_package_manager_internal_client::PackageManagerInternal> {
        self.lock().package_manager_internal.clone()
    }
    pub(in crate::native_device_idle) fn injector(&self) -> &NativeDeviceIdleInjector { &self.construction.injector }
    pub(in crate::native_device_idle) fn resource_ids(&self) -> DeviceIdleResourceIds { self.construction.resource_ids }
    pub(in crate::native_device_idle) fn app_scheduling_executor(&self) -> HandlerExecutor {
        self.construction.app_scheduling_executor.clone()
    }
    pub(in crate::native_device_idle) fn device_config(&self) -> &native_device_config_system_server::SystemServerDeviceConfig {
        &self.construction.device_config
    }

    pub(in crate::native_device_idle) fn prepare_broadcast_fields(&self) -> Result<(), CallbackFailure> {
        use native_broadcast_options::*;
        let mut options = BroadcastOptions::make_basic();
        options.set_delivery_group_policy(DELIVERY_GROUP_POLICY_MOST_RECENT)
            .set_deferral_policy(DEFERRAL_POLICY_UNTIL_ACTIVE);
        let options = Arc::new(options.snapshot().map_err(CallbackFailure::new)?);
        let mut idle = native_intent::Intent::with_action("android.os.action.DEVICE_IDLE_MODE_CHANGED");
        idle.add_flags(0x4000_0000 | 0x1000_0000);
        self.lock().idle_intent = Some(idle);
        let mut light = native_intent::Intent::with_action("android.os.action.LIGHT_DEVICE_IDLE_MODE_CHANGED");
        light.add_flags(0x4000_0000 | 0x1000_0000);
        self.lock().light_idle_intent = Some(light);
        self.lock().delivery_options = Some(options);
        let mut permanent = native_intent::Intent::with_action("android.os.action.POWER_SAVE_WHITELIST_CHANGED");
        permanent.add_flags(0x4000_0000);
        self.lock().allowlist_intent = Some(permanent);
        let mut temporary = native_intent::Intent::with_action("android.os.action.POWER_SAVE_TEMP_WHITELIST_CHANGED");
        temporary.add_flags(0x4000_0000);
        self.lock().temp_allowlist_intent = Some(temporary);
        Ok(())
    }

    pub(in crate::native_device_idle) fn register_receivers(&self,
        receiver: Box<dyn native_framework::native_activity_thread_runtime::NativeBroadcastReceiver>,
        interactivity: Box<dyn native_framework::native_activity_thread_runtime::NativeBroadcastReceiver>)
        -> Result<(), CallbackFailure> {
        use native_framework::native_activity_thread_runtime::{NativeBroadcastReceiverObject, ReceiverRegistrationSpec};
        let object = NativeBroadcastReceiverObject::new(receiver);
        let id = native_appops_framework_client::receiver_id_for_object(
            "com.android.server.DeviceIdleController$1", object.identity_hash_code());
        let dispatcher = Arc::new(self.construction.system_thread.broadcast_receiver_in_context(
            self.context(), &object, None).map_err(|error| error.into_callback_failure())?);
        self.lock().receiver = Some(dispatcher.clone());
        for action in ["android.intent.action.BATTERY_CHANGED", "android.intent.action.PACKAGE_REMOVED",
            "android.net.conn.CONNECTIVITY_CHANGE"] {
            let mut filter = native_intent::IntentFilter::default();
            filter.add_action(action);
            if action == "android.intent.action.PACKAGE_REMOVED" { filter.schemes.push("package".to_owned()); }
            dispatcher.register_filter(ReceiverRegistrationSpec { filter,
                package_name: self.context().package_name(),
                feature_id: self.context().attribution_tag().map(str::to_owned),
                receiver_id: Some(id.clone()), required_permission: None,
                user_id: self.context().user_id() as i32, flags: 0 })
                .map_err(|error| error.into_callback_failure())?;
        }
        let object = NativeBroadcastReceiverObject::new(interactivity);
        // Original second BroadcastReceiver field, not another dispatcher for mReceiver.
        let id = native_appops_framework_client::receiver_id_for_object(
            "com.android.server.DeviceIdleController$5", object.identity_hash_code());
        let dispatcher = Arc::new(self.construction.system_thread.broadcast_receiver_in_context(
            self.context(), &object, None).map_err(|error| error.into_callback_failure())?);
        self.lock().interactivity_receiver = Some(dispatcher.clone());
        let mut filter = native_intent::IntentFilter::default();
        filter.add_action("android.intent.action.SCREEN_OFF");
        filter.add_action("android.intent.action.SCREEN_ON");
        dispatcher.register_filter(ReceiverRegistrationSpec { filter,
            package_name: self.context().package_name(),
            feature_id: self.context().attribution_tag().map(str::to_owned), receiver_id: Some(id),
            required_permission: None, user_id: self.context().user_id() as i32, flags: 0 })
            .map_err(|error| error.into_callback_failure())?;
        Ok(())
    }

    pub(in crate::native_device_idle) fn set_allowlists(&self, snapshot: &crate::native_device_idle::AllowlistSnapshot)
        -> Result<(), CallbackFailure> {
        let activity = self.lock().local_activity_manager.clone();
        (self.construction.set_activity_allowlists)(activity.as_deref().ok_or_else(null_dereference)?,
            &snapshot.all_app_ids, &snapshot.except_idle_app_ids)?;
        let power = self.local_power()?;
        (self.construction.set_power_allowlist)(&power, &snapshot.all_app_ids)
    }

    pub(in crate::native_device_idle) fn local_power(&self)
        -> Result<Arc<power_manager_internal::PowerManagerInternal>, CallbackFailure> {
        self.lock().local_power_manager.clone().ok_or_else(null_dereference)
    }

    pub(in crate::native_device_idle) fn register_screen(&self, observer: Arc<dyn DeviceIdleScreenObserver>)
        -> Result<(), CallbackFailure> {
        let activity = self.lock().local_activity_task_manager.clone();
        (self.construction.register_screen_observer)(activity.as_deref().ok_or_else(null_dereference)?, observer)
    }

    pub(in crate::native_device_idle) fn register_emergency(&self, listener: native_telephony_callback::TelephonyCallback)
        -> Result<(), CallbackFailure> {
        self.lock().emergency_listener = Some(listener.clone());
        let manager = self.injector().telephony_manager()?;
        manager.as_ref().ok_or_else(null_dereference)?.register_telephony_callback(
            self.construction.app_scheduling_executor_handler.clone(), &listener).map_err(crate::native_device_idle::injector::status_failure)
    }

    pub(in crate::native_device_idle) fn pass_allowlists(&self, snapshot: &crate::native_device_idle::AllowlistSnapshot)
        -> Result<(), CallbackFailure> {
        (self.construction.pass_tracker_allowlists)(&snapshot.except_idle_app_ids,
            &snapshot.user_app_ids, &snapshot.temporary_app_ids)
    }

    pub(in crate::native_device_idle) fn is_interactive(&self) -> Result<bool, CallbackFailure> {
        let power = self.lock().power_manager.clone();
        power.as_ref().ok_or_else(null_dereference)?.is_interactive().map_err(crate::native_device_idle::injector::status_failure)
    }

    pub(in crate::native_device_idle) fn is_alarm_idling(&self) -> Result<bool, CallbackFailure> {
        let alarm = self.lock().local_alarm_manager.clone();
        let result = alarm.as_ref().ok_or_else(null_dereference)?.is_idling();
        #[cfg(native_services_image)]
        let result = result.map_err(crate::native_alarm::alarm_status);
        result.map_err(crate::native_device_idle::injector::status_failure)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(native_services_image)]
use native_framework::{native_appops_framework_client, native_broadcast_options, native_framework_service_manager, native_power_manager_client, native_sensor_manager_reference, native_telephony_callback};
