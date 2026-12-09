// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native AlarmManagerService authority and owner-specific integration boundaries.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(target_os = "android")]
use native_framework::native_intent;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_alarm::kernel::KernelAlarmBackend;
use crate::native_alarm::model::{
    app_id, convert_to_elapsed, is_core_uid, max_trigger_time, user_id, Alarm, AlarmClockInfo,
    AlarmCalendarFailure, AlarmError, AlarmType, CallerIdentity, ClockSnapshot, DeliveryIdentity, DeliveryTarget,
    DispatchOutcome, ExactAllowReason, IdleOptions, PendingIntentKind, SetAlarmRequest,
    FLAG_ALLOW_WHILE_IDLE, FLAG_ALLOW_WHILE_IDLE_COMPAT, FLAG_ALLOW_WHILE_IDLE_UNRESTRICTED,
    FLAG_IDLE_UNTIL, FLAG_PRIORITIZE, FLAG_STANDALONE, FLAG_WAKE_FROM_IDLE, IS_WAKEUP_MASK,
    POLICY_REQUESTER, SYSTEM_UID, TIME_CHANGED_MASK, USER_SYSTEM,
};
use native_framework::native_core_oj::{native_calendar, native_time_zone};
use crate::native_alarm::policy::{AlarmConstants, AlarmPolicyFacts, PolicyState};
#[path = "boot.rs"]
mod boot;
#[path = "constants.rs"]
mod constants;
use crate::native_alarm::removal::{RemovalReason, RemovedAlarm};
use crate::native_alarm::store::LazyAlarmStore;
use native_system_clock_client::elapsed_realtime;
use native_system_time::current_time_millis;
use once_cell::sync::OnceCell;
use parking_lot::{ReentrantMutex, ReentrantMutexGuard};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// Stable ServiceManager registration name for `IAlarmManager`.
pub const ALARM_SERVICE_NAME: &str = "alarm";
/// AOSP name of the sole blocking kernel-alarm waiter thread.
pub const ALARM_THREAD_NAME: &str = "AlarmManager";
const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;

/// Permission/AppOps/compat authority. Every query is live; Alarm keeps no copied permission
/// database. Watcher callbacks re-enter through `on_exact_alarm_permission_changed()`.
pub trait AlarmPermissionEffects: Send + Sync {
    /// Enforces `UPDATE_DEVICE_STATS` for a supplied WorkSource.
    fn enforce_update_device_stats(&self, caller: CallerIdentity) -> Result<(), AlarmError>;
    /// Enforces `SCHEDULE_PRIORITIZED_ALARM`.
    fn enforce_schedule_prioritized_alarm(&self, caller: CallerIdentity) -> Result<(), AlarmError>;
    /// Enforces `SET_TIME`.
    fn enforce_set_time(&self, caller: CallerIdentity) -> Result<(), AlarmError>;
    /// Enforces `SET_TIME_ZONE`.
    fn enforce_set_time_zone(&self, caller: CallerIdentity) -> Result<(), AlarmError>;
    /// Enforces `INTERACT_ACROSS_USERS_FULL`.
    fn enforce_interact_across_users_full(&self, caller: CallerIdentity) -> Result<(), AlarmError>;
    /// Enforces `DUMP`.
    fn enforce_dump(&self, caller: CallerIdentity) -> Result<(), AlarmError>;
    /// Returns whether exact-alarm permission enforcement compat is enabled.
    fn exact_alarm_change_enabled(
        &self,
        package: Option<&str>,
        user: i32,
    ) -> Result<bool, AlarmError>;
    /// Returns whether USE_EXACT_ALARM policy applies to the package.
    fn use_exact_alarm_enabled(&self, package: Option<&str>, user: i32)
        -> Result<bool, AlarmError>;
    /// Returns whether SCHEDULE_EXACT_ALARM defaults denied for the package.
    fn schedule_exact_denied_by_default(
        &self,
        package: Option<&str>,
        user: i32,
    ) -> Result<bool, AlarmError>;
    /// PermissionManager.checkPermissionForPreflight(USE_EXACT_ALARM, PID_UNKNOWN, uid, package).
    fn use_exact_alarm_preflight(
        &self,
        package: Option<&str>,
        uid: i32,
    ) -> Result<bool, AlarmError>;
    /// PermissionManager.checkPermissionForPreflight(SCHEDULE_EXACT_ALARM, PID_UNKNOWN, uid, package).
    fn schedule_exact_alarm_preflight(&self, package: &str, uid: i32) -> Result<bool, AlarmError>;
    /// AppOps.checkOpNoThrow(OP_SCHEDULE_EXACT_ALARM), including MODE_DEFAULT, not a policy bool.
    fn schedule_exact_alarm_app_op(
        &self,
        package: Option<&str>,
        uid: i32,
    ) -> Result<i32, AlarmError>;
    /// AppOpsManager.opToDefaultMode(OP_SCHEDULE_EXACT_ALARM), from the AppOps catalog.
    fn schedule_exact_alarm_default_app_op(&self) -> Result<i32, AlarmError>;
    /// Context.checkPermission(SCHEDULE_EXACT_ALARM, PID_UNKNOWN, uid), not preflight.
    fn schedule_exact_alarm_permission_check(&self, uid: i32) -> Result<bool, AlarmError>;
    /// PermissionManagerServiceInternal.getAppOpPermissionPackages(SCHEDULE_EXACT_ALARM).
    fn schedule_exact_alarm_packages(&self) -> Result<Vec<String>, AlarmError>;
    /// Phase-500 IAppOpsService.startWatchingMode registration. The effect retains the callback
    /// for Alarm's process lifetime; the callback runs through AppOps' original dispatch queue.
    fn start_watching_exact_alarm_mode(
        &self,
        owner: Arc<NativeAlarmManagerService>,
    ) -> Result<(), AlarmError>;
    /// PermissionManagerService.killUid original identity-clear/AMS/finally boundary.
    fn kill_uid(&self, app_id: i32, user_id: i32, reason: &str) -> Result<(), AlarmError>;
    /// Returns whether minimum-window enforcement compat is enabled.
    fn minimum_window_change_enabled(&self, package: &str, user: i32) -> Result<bool, AlarmError>;
    /// Returns whether exact access must not elevate standby bucket policy.
    fn schedule_exact_does_not_elevate_bucket(
        &self,
        package: &str,
        user: i32,
    ) -> Result<bool, AlarmError>;
}

/// Original AMS wakeup accounting on the same published ActivityManager authority.
pub trait AlarmActivityEffects: Send + Sync {
    /// Reports delivery of a wakeup alarm.
    fn note_wakeup_alarm(&self, alarm: &Alarm) -> Result<(), AlarmError>;
}

/// Process-local observer of in-flight broadcast alarm transitions.
pub trait AlarmInFlightListener: Send + Sync {
    /// Signals that a broadcast alarm for the UID became pending.
    fn broadcast_alarm_pending(&self, uid: i32) -> Result<(), AlarmError>;
    /// Signals that a broadcast alarm for the UID completed.
    fn broadcast_alarm_complete(&self, uid: i32) -> Result<(), AlarmError>;
}

/// Remaining external effects of Alarm callbacks. Queueing and Handler identity are owned by
/// AlarmManager itself; these implementations must not introduce another executor or timer.
pub trait AlarmHandlerEffects: Send + Sync {
    /// On AlarmHandler message 2, writes NEXT_ALARM_FORMATTED and broadcasts the changed
    /// next alarm clock for one user, outside AlarmManagerService.mLock.
    fn next_alarm_clock_changed(
        &self,
        user: i32,
        alarm: Option<&AlarmClockInfo>,
    ) -> Result<(), AlarmError>;
}

/// Live authorities needed to construct and start AlarmManagerService.
pub struct NativeAlarmDependencies {
    /// Permission, AppOps, and compat boundary.
    pub permissions: Arc<dyn AlarmPermissionEffects>,
    /// Original SystemService Context; PendingIntent obtains its application Binder from here.
    pub framework: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
}

/// Operational callbacks resolved by their original downstream owner paths. They are not
/// constructor/onStart prerequisites: AOSP's onStart starts its Handler and AlarmThread before
/// phase-500 AppStateTracker/UsageStats registration or the first alarm delivery.
pub struct NativeAlarmOperationalDependencies {
    /// AMS/BatteryStats alarm accounting, retaining the original AMS authority.
    pub activity: Arc<dyn AlarmActivityEffects>,
}

#[derive(Clone)]
struct InFlight {
    alarm: Alarm,
    stats: crate::native_alarm::stats::FlightStats,
}

struct TimeTick {
    intent: native_intent::Intent,
    options: native_framework::native_activity_thread_runtime::SendBroadcastOptions,
    trigger: binder::Strong<
        dyn native_alarm_listener_aidl::aidl::android::app::IAlarmListener::IAlarmListener,
    >,
}

struct State {
    exact_alarm_candidates: BTreeSet<i32>,
    last_op_schedule_exact_alarm: BTreeMap<i32, i32>,
    priorities: BTreeMap<Option<String>, Arc<crate::native_alarm::model::PriorityClass>>,
    current_sequence: i32,
    last_wakeup: i64,
    last_trigger: i64,
    last_time_change_clock_time: i64,
    last_time_change_realtime: i64,
    num_time_changed: i32,
    num_delayed_alarms: i32,
    total_delay_time: i64,
    max_delay_time: i64,
    noninteractive_time: i64,
    time_tick: Option<TimeTick>,
    last_tick_received: i64,
    last_tick_set: i64,
    date_change_sender: Option<native_framework::native_pending_intent_client::NativePendingIntent>,
    clock_receiver: Option<native_framework::native_activity_thread_runtime::NativeRegisteredReceiver>,
    background_intent: native_intent::Intent,
    store: LazyAlarmStore,
    policy: PolicyState,
    constants: AlarmConstants,
    next_alarm_id: u64,
    broadcast_ref_count: i32,
    send_count: i32,
    send_finish_count: i32,
    listener_count: i32,
    listener_finish_count: i32,
    alarms_per_uid: BTreeMap<i32, usize>,
    removal_history: BTreeMap<i32, VecDeque<RemovedAlarm>>,
    pending_background: BTreeMap<i32, Vec<Alarm>>,
    pending_nonwakeup: Vec<Alarm>,
    in_flight: Vec<InFlight>,
    broadcast_stats: crate::native_alarm::stats::BroadcastStatistics,
    in_flight_listeners: Vec<Arc<dyn AlarmInFlightListener>>,
    pending_idle_until: Option<u64>,
    next_wake_from_idle: Option<u64>,
    next_alarm_clock_for_user: BTreeMap<i32, AlarmClockInfo>,
    pending_next_alarm_clock_changed_for_user: BTreeSet<i32>,
    interactive: bool,
    app_standby_parole: bool,
    noninteractive_start: i64,
    last_alarm_delivery: i64,
    next_nonwakeup_delivery: i64,
    start_current_delay: i64,
}

impl State {
    fn new(constants: AlarmConstants) -> Self {
        Self {
            exact_alarm_candidates: BTreeSet::new(),
            last_op_schedule_exact_alarm: BTreeMap::new(),
            priorities: BTreeMap::new(),
            current_sequence: 0,
            last_wakeup: 0,
            last_trigger: 0,
            last_time_change_clock_time: 0,
            last_time_change_realtime: 0,
            num_time_changed: 0,
            num_delayed_alarms: 0,
            total_delay_time: 0,
            max_delay_time: 0,
            noninteractive_time: 0,
            time_tick: None,
            last_tick_received: 0,
            last_tick_set: 0,
            date_change_sender: None,
            clock_receiver: None,
            background_intent: native_intent::Intent {
                flags: native_intent::FLAG_FROM_BACKGROUND,
                ..native_intent::Intent::default()
            },
            policy: PolicyState::new(&constants),
            constants,
            store: LazyAlarmStore::default(),
            next_alarm_id: 1,
            broadcast_ref_count: 0,
            send_count: 0,
            send_finish_count: 0,
            listener_count: 0,
            listener_finish_count: 0,
            alarms_per_uid: BTreeMap::new(),
            removal_history: BTreeMap::new(),
            pending_background: BTreeMap::new(),
            pending_nonwakeup: Vec::new(),
            in_flight: Vec::new(),
            broadcast_stats: crate::native_alarm::stats::BroadcastStatistics::new(),
            in_flight_listeners: Vec::new(),
            pending_idle_until: None,
            next_wake_from_idle: None,
            next_alarm_clock_for_user: BTreeMap::new(),
            pending_next_alarm_clock_changed_for_user: BTreeSet::new(),
            interactive: true,
            app_standby_parole: false,
            noninteractive_start: 0,
            last_alarm_delivery: 0,
            next_nonwakeup_delivery: 0,
            start_current_delay: 0,
        }
    }

    fn allocate_alarm_id(&mut self) -> Result<u64, AlarmError> {
        let id = self.next_alarm_id;
        self.next_alarm_id = self
            .next_alarm_id
            .checked_add(1)
            .ok_or_else(|| AlarmError::IllegalState("alarm id overflow".to_owned()))?;
        Ok(id)
    }

    fn record_nonwakeup_delay(&mut self, now: i64) {
        let delay = now.wrapping_sub(self.start_current_delay);
        self.total_delay_time = self.total_delay_time.wrapping_add(delay);
        self.max_delay_time = self.max_delay_time.max(delay);
    }

    fn defer_nonwakeup(&mut self, alarms: &mut Vec<Alarm>, now: i64) {
        if self.pending_nonwakeup.is_empty() {
            self.start_current_delay = now;
            self.next_nonwakeup_delivery =
                now.wrapping_add(current_nonwakeup_fuzz(self, now).wrapping_mul(3) / 2);
        }
        self.num_delayed_alarms = self.num_delayed_alarms.wrapping_add(alarms.len() as i32);
        self.pending_nonwakeup.append(alarms);
    }

    fn decrement_count(&mut self, uid: i32) {
        if let Some(count) = self.alarms_per_uid.get_mut(&uid) {
            if *count <= 1 {
                self.alarms_per_uid.remove(&uid);
            } else {
                *count -= 1;
            }
        }
    }
}

/// AlarmManagerService authority, including policy, store, delivery, and in-flight state.
pub struct NativeAlarmManagerService {
    boot: Mutex<boot::BootState>,
    // AOSP creates these in onStart, not in the SystemService constructor. Once published,
    // they remain fields of this one owner for its process lifetime.
    handler: OnceCell<crate::native_alarm::handler::AlarmHandler>,
    listener_death: OnceCell<native_framework::native_binder_death::BinderDeathRecipient>,
    completion: binder::Strong<dyn native_alarm_listener_aidl::aidl::android::app::IAlarmCompleteListener::IAlarmCompleteListener>,
    // Non-owning route for creating callbacks that retain this same service while in transit.
    self_ref: Weak<Self>,
    log: native_framework::native_internal_local_log::LocalLog,
    stat_logger: native_framework::native_stat_logger::StatLogger<3>,
    dependencies: NativeAlarmDependencies,
    operational: OnceCell<NativeAlarmOperationalDependencies>,
    handler_effects: OnceCell<Arc<dyn AlarmHandlerEffects>>,
    // Constructor's nullable LocalServices.getService(EconomyManagerInternal); do not requery
    // at phase 500 or turn absence into an early readiness barrier.
    _economy_manager_internal: Option<crate::native_tare_service::EconomyManagerInternal>,
    // The original LocalServices/phase-500 assignments are not constructor prerequisites.
    // Before that phase, DeviceIdle is nullable and AppStateTracker's set branch is skipped.
    local_device_idle: OnceCell<Option<Arc<crate::native_device_idle::DeviceIdleInternal>>>,
    app_state_tracker: OnceCell<Arc<crate::native_appstate_tracker_device_idle::NativeAppStateTrackerDeviceIdleOwner>>,
    // Assigned at the original phase-500 LocalServices lookup, after AppStandby registration.
    // Before that phase the Java field is null; a missing LocalService remains a null field.
    battery_stats_internal: OnceCell<Option<Arc<crate::native_battery_stats_device_idle::NativeBatteryStatsDeviceIdleOwner>>>,
    kernel: OnceCell<Option<Arc<KernelAlarmBackend>>>,
    // Original mLock may be reentered through local owner callbacks. The separate field lock
    // only protects Rust borrows and must not survive calls into those callbacks.
    serial: Arc<ReentrantMutex<()>>,
    _metrics: OnceCell<crate::native_alarm::metrics::MetricsHelper>,
    // setTimeZoneImpl synchronizes on the service object, not on mLock. Its broadcasts and
    // midnight rescheduling run after releasing this distinct original monitor.
    time_zone_serial: ReentrantMutex<()>,
    state: Mutex<State>,
    system_ui_uid: AtomicI32,
    package_manager_internal: Mutex<Option<native_package_manager_internal_client::PackageManagerInternal>>,
    activity_manager_internal: Mutex<Option<ActivityManagerInternal>>,
    wake_lock: Mutex<Option<Arc<native_framework::native_power_manager_client::PowerWakeLock>>>,
    // Original per-service objects; snapshots copy values into each scheduled alarm.
    // This borrow lock never crosses Context/Binder or owner callbacks.
    options: Mutex<crate::native_alarm::options::Options>,
}

// ClockReceiver belongs to this Alarm authority; LoadedApk/ActivityThread owns dispatch on
// the existing system main Looper, not AlarmHandler or a new timer/executor.
struct ClockReceiver(Arc<NativeAlarmManagerService>);
impl native_framework::native_activity_thread_runtime::NativeBroadcastReceiver for ClockReceiver {
    fn on_receive(
        &mut self,
        delivery: &native_framework::native_activity_thread_runtime::BroadcastDelivery,
        _pending: &mut native_framework::native_activity_thread_runtime::BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let action = delivery
            .intent
            .action
            .as_deref()
            .ok_or("ClockReceiver Intent.action == null")?;
        self.0
            .on_clock_broadcast(action)
            .map_err(|error| native_handler_runtime::CallbackFailure::new(error).into())
    }
}

struct ChargingReceiver(Arc<NativeAlarmManagerService>);
impl native_framework::native_activity_thread_runtime::NativeBroadcastReceiver for ChargingReceiver {
    fn on_receive(
        &mut self,
        delivery: &native_framework::native_activity_thread_runtime::BroadcastDelivery,
        _: &mut native_framework::native_activity_thread_runtime::BroadcastPendingResult,
    ) -> Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        // String constant.equals(null) is false, not an exception. Queue replacement is two
        // original Handler calls, not an atomic new scheduler or an immediate policy update.
        self.0
            .alarm_handler()
            .charging_changed(
                self.0.clone(),
                delivery.intent.action.as_deref() == Some("android.os.action.CHARGING"),
            )
            .map_err(|error| native_handler_runtime::CallbackFailure::new(error).into())
    }
}

struct UninstallReceiver(Arc<NativeAlarmManagerService>);
impl native_framework::native_activity_thread_runtime::NativeBroadcastReceiver for UninstallReceiver {
    fn on_receive(
        &mut self,
        delivery: &native_framework::native_activity_thread_runtime::BroadcastDelivery,
        pending: &mut native_framework::native_activity_thread_runtime::BroadcastPendingResult,
    ) -> Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        self.0
            .on_uninstall_broadcast(&delivery.intent, pending)
            .map_err(|error| native_handler_runtime::CallbackFailure::new(error).into())
    }
}

struct InteractiveStateReceiver(Arc<NativeAlarmManagerService>);
impl native_framework::native_activity_thread_runtime::NativeBroadcastReceiver for InteractiveStateReceiver {
    fn on_receive(
        &mut self,
        delivery: &native_framework::native_activity_thread_runtime::BroadcastDelivery,
        _: &mut native_framework::native_activity_thread_runtime::BroadcastPendingResult,
    ) -> Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        self.0
            .interactive_changed(
                delivery.intent.action.as_deref() == Some("android.intent.action.SCREEN_ON"),
            )
            .map_err(|error| native_handler_runtime::CallbackFailure::new(error).into())
    }
}

impl NativeAlarmManagerService {
    /// Original phase-500 final MetricsHelper.registerPuller call. The lifecycle consumer must
    /// invoke this only after its BatteryStatsInternal and Context RoleManager assignments.
    pub fn phase_500_register_puller(
        self: &Arc<Self>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self._metrics
            .get()
            .expect("MetricsHelper assigned by onStart")
            .register_puller(self.clone())
    }

    /// MetricsHelper's supplier/count order under the same mLock. PendingIntent type getters
    /// execute at their original separate counts, not from a cached alarm-kind projection.
    pub(crate) fn pending_alarm_metrics(&self, now: i64) -> Result<[i32; 13], AlarmError> {
        let _serial = self.lock_serial();
        let mut result = [0i32; 13];
        result[0] = self.lock_state()?.store.as_list().len() as i32;
        for (field, count) in result.iter_mut().enumerate().skip(1) {
            let revision = self.lock_state()?.store.delivery_revision();
            let mut index = 0;
            loop {
                let next = { self.lock_state()?.store.delivery_at(index, revision)? };
                let Some(alarm) = next else { break; };
                index += 1;
                let matches = match field {
                    1 => alarm.window_length_millis == 0,
                    2 => alarm.wakeup,
                    3 => alarm.flags & FLAG_ALLOW_WHILE_IDLE != 0,
                    4 => alarm.flags & FLAG_PRIORITIZE != 0,
                    5..=7 => match &alarm.target {
                        DeliveryTarget::PendingIntent(target) => {
                            let kind = target
                                .operation
                                .info()
                                .map_err(AlarmError::PendingIntent)?
                                .kind;
                            match field {
                                5 => kind == PendingIntentKind::ForegroundService,
                                6 => kind == PendingIntentKind::Activity,
                                _ => kind == PendingIntentKind::Service,
                            }
                        }
                        _ => false,
                    },
                    8 => matches!(&alarm.target, DeliveryTarget::DirectListener { .. }),
                    9 => alarm.requested_elapsed() > now.wrapping_add(365 * DAY_MILLIS),
                    10 => alarm.repeat_interval_millis != 0,
                    11 => alarm.alarm_clock.is_some(),
                    12 => alarm.alarm_type.is_rtc(),
                    _ => unreachable!("fixed MetricsHelper field order"),
                };
                if matches {
                    *count = count.wrapping_add(1);
                }
            }
        }
        Ok(result)
    }

    /// Constructs the unpublished owner. Runtime effects of onStart are deferred to that entry;
    /// Binder/LocalService publication and phase 500 are still separate unfinished work.
    pub fn compose(
        dependencies: NativeAlarmDependencies,
        constants: AlarmConstants,
    ) -> Result<Arc<Self>, AlarmError> {
        let options = crate::native_alarm::options::Options::new();
        let serial = Arc::new(ReentrantMutex::new(()));
        Ok(Arc::new_cyclic(|self_ref| {
            Self {
            boot: Mutex::new(boot::BootState::default()),
            handler: OnceCell::new(),
            listener_death: OnceCell::new(),
            completion: native_alarm_listener_aidl::aidl::android::app::IAlarmCompleteListener::BnAlarmCompleteListener::new_binder(
                crate::native_alarm::listener::AlarmCompleteListener(self_ref.clone()), binder::BinderFeatures::default()),
            self_ref: self_ref.clone(),
            log: native_framework::native_internal_local_log::LocalLog::new("AlarmManager"),
            // Original fixed "Alarm manager stats" heading, retained without a heap copy.
            stat_logger: native_framework::native_stat_logger::StatLogger::new_with_tag(
                Some(&[65,108,97,114,109,32,109,97,110,97,103,101,114,32,115,116,97,116,115]), &[
                "REORDER_ALARMS_FOR_STANDBY", "HAS_SCHEDULE_EXACT_ALARM", "REORDER_ALARMS_FOR_TARE"]),
            dependencies,
            operational: OnceCell::new(),
            handler_effects: OnceCell::new(),
            _economy_manager_internal: crate::native_tare_service::EconomyManagerInternal::get(),
            local_device_idle: OnceCell::new(),
            app_state_tracker: OnceCell::new(),
            battery_stats_internal: OnceCell::new(),
            kernel: OnceCell::new(),
            serial,
            _metrics: OnceCell::new(),
            time_zone_serial: ReentrantMutex::new(()),
            state: Mutex::new(State::new(constants)),
            system_ui_uid: AtomicI32::new(0),
            package_manager_internal: Mutex::new(None),
            activity_manager_internal: Mutex::new(None),
            wake_lock: Mutex::new(None),
            options: Mutex::new(options),
        }
        }))
    }

    /// Attaches the actual AMS wakeup consumer. History start/finish and phase-500 policy
    /// already use their original fields; they are not dependencies of this delivery edge.
    pub fn attach_operational_dependencies(
        &self,
        dependencies: NativeAlarmOperationalDependencies,
    ) -> Result<(), AlarmError> {
        self.operational.set(dependencies).map_err(|_| {
            AlarmError::IllegalState(
                "Alarm operational authorities were already attached".to_owned(),
            )
        })
    }

    /// Attaches only message-2's Context/Settings effects. AOSP does not wait for the
    /// unrelated phase-500 policy and delivery authorities before this Handler may run.
    pub fn attach_handler_effects(
        &self,
        effects: Arc<dyn AlarmHandlerEffects>,
    ) -> Result<(), AlarmError> {
        self.handler_effects.set(effects).map_err(|_| {
            AlarmError::IllegalState("Alarm Handler effects were already attached".to_owned())
        })
    }

    fn operational(&self) -> Result<&NativeAlarmOperationalDependencies, AlarmError> {
        self.operational.get().ok_or_else(|| {
            AlarmError::IllegalState(
                "Alarm operational authorities are not yet available".to_owned(),
            )
        })
    }

    fn alarm_wake_lock(
        &self,
    ) -> Result<Arc<native_framework::native_power_manager_client::PowerWakeLock>, AlarmError> {
        self.wake_lock
            .lock()
            .expect("Alarm wakelock field")
            .clone()
            .ok_or_else(|| AlarmError::IllegalState("NullPointerException: Alarm mWakeLock".into()))
    }

    fn set_wakelock_work_source(&self, alarm: &Alarm, first: bool) -> Result<(), AlarmError> {
        let wake_lock = self.alarm_wake_lock()?;
        wake_lock.set_history_tag(if first {
            alarm.stats_tag.as_deref()
        } else {
            None
        });
        // The original catch surrounds attribution, not acquire/release. A failed update keeps
        // the Framework WorkSource copy, then tries the original OS-attribution fallback.
        let attributed = if let Some(source) = &alarm.work_source {
            Some(wake_lock.set_work_source(Some(source)))
        } else if alarm.creator_uid >= 0 {
            Some(wake_lock.set_work_source_uid(Some(alarm.creator_uid)))
        } else {
            None
        };
        if matches!(attributed, Some(Ok(()))) {
            return Ok(());
        }
        wake_lock
            .set_work_source(None)
            .map_err(|error| AlarmError::Power(Arc::new(error)))
    }

    fn lock_serial(&self) -> ReentrantMutexGuard<'_, ()> {
        self.serial.lock()
    }

    fn alarm_handler(&self) -> &crate::native_alarm::handler::AlarmHandler {
        self.handler
            .get()
            .expect("AlarmHandler has been created by onStart")
    }

    fn listener_death_recipient(&self) -> &native_framework::native_binder_death::BinderDeathRecipient {
        self.listener_death
            .get()
            .expect("Alarm listener death recipient has been created by onStart")
    }

    fn post_alarm_message(
        &self,
        message: crate::native_alarm::handler::AlarmMessage,
        delay: i64,
    ) -> Result<(), AlarmError> {
        self.alarm_handler().send(
            self.self_ref.upgrade().expect("Alarm owner is alive"),
            message,
            delay,
        )
    }

    pub(crate) fn handle_alarm_message(
        &self,
        message: crate::native_alarm::handler::AlarmMessage,
    ) -> Result<(), AlarmError> {
        match message {
            crate::native_alarm::handler::AlarmMessage::AlarmEvent => self.process_handler_alarm_event(),
            crate::native_alarm::handler::AlarmMessage::SendNextAlarmClockChanged => {
                self.send_next_alarm_clock_changed()
            }
            crate::native_alarm::handler::AlarmMessage::ListenerTimeout(who) => self.listener_timed_out(&who),
            crate::native_alarm::handler::AlarmMessage::ReportAlarmsActive(active) => {
                // AlarmHandler message 4 reads the phase-500 mLocalDeviceIdleController field.
                // A null LocalService is the original no-op branch; a present one calls the
                // same DeviceIdle owner synchronously on this Handler thread.
                if let Some(controller) = self.local_device_idle.get().and_then(Option::as_ref) {
                    controller
                        .set_alarms_active(active)
                        .map_err(|error| AlarmError::DeviceIdle(Arc::new(error)))?;
                }
                Ok(())
            }
            crate::native_alarm::handler::AlarmMessage::ChargingStatusChanged(charging) => {
                self.charging_status_changed(charging)
            }
            crate::native_alarm::handler::AlarmMessage::RemoveExactAlarms(uid, package) => {
                self.exact_alarm_permission_revoked(uid, package.as_deref(), true)
            }
            crate::native_alarm::handler::AlarmMessage::RefreshExactAlarmCandidates => {
                self.refresh_exact_alarm_candidates()
            }
            crate::native_alarm::handler::AlarmMessage::CheckExactAlarmPermissionOnUpdate(uid, package) => {
                if !self.has_schedule_exact_alarm_internal(&package, uid)?
                    && !self.has_use_exact_alarm_internal(&package, uid)?
                {
                    self.exact_alarm_permission_revoked(uid, Some(&package), false)?;
                }
                Ok(())
            }
            crate::native_alarm::handler::AlarmMessage::RemoveCanceled(operation) => match operation {
                Some(operation) => self.remove_with_reason(
                    &DeliveryIdentity::PendingIntent(operation.as_binder()),
                    RemovalReason::PendingIntentCancelled,
                ),
                None => Ok(()), // Original removeLocked(null, null) quietly returns.
            },
            crate::native_alarm::handler::AlarmMessage::RemoveCachedListeners(uid) => {
                self.remove_exact_listeners_for_cached_uid(uid)
            }
            crate::native_alarm::handler::AlarmMessage::StandbyChanged(user, package)
            | crate::native_alarm::handler::AlarmMessage::TemporaryQuotaChanged(user, package) => {
                self.standby_package_changed(user, &package)
            }
            crate::native_alarm::handler::AlarmMessage::DenyListChanged(packages, added) => {
                self.exact_alarm_deny_list_changed(&packages, added)
            }
        }
    }

    fn lock_state(&self) -> Result<MutexGuard<'_, State>, AlarmError> {
        self.state
            .lock()
            .map_err(|_| AlarmError::IllegalState("alarm state lock poisoned".to_owned()))
    }

    fn calculate_delivery_priorities(
        &self,
        alarms: &mut [Alarm],
        new_generation: bool,
    ) -> Result<(), AlarmError> {
        // Callers retain the original mLock. Only triggerAlarmsLocked advances mCurrentSeq;
        // merging pending/background alarms must update the same package objects/generation.
        let mut state = self.lock_state()?;
        if new_generation {
            state.current_sequence = state.current_sequence.wrapping_add(1);
        }
        let sequence = state.current_sequence;
        let tick = state
            .time_tick
            .as_ref()
            .map(|tick| tick.trigger.as_binder());
        for alarm in alarms {
            let priority = dispatch_priority(alarm, tick.as_ref());
            let class = alarm.priority_class.get_or_insert_with(|| {
                state
                    .priorities
                    .entry(alarm.source_package.clone())
                    .or_insert_with(|| Arc::new(crate::native_alarm::model::PriorityClass::new(sequence)))
                    .clone()
            });
            class.update(sequence, priority);
        }
        Ok(())
    }

    fn verify_calling_package(&self, caller: &CallerIdentity) -> Result<(), AlarmError> {
        let expected = self.package_uid(&caller.package_name, user_id(caller.uid), 0)?;
        if expected != Some(caller.uid) {
            return Err(AlarmError::Security(format!(
                "Package {} does not belong to the calling uid {}",
                caller.package_name, caller.uid
            )));
        }
        Ok(())
    }

    fn exact_permission_exempt(&self, uid: i32) -> Result<bool, AlarmError> {
        if is_core_uid(uid) || app_id(uid) == app_id(self.system_ui_uid.load(Ordering::Relaxed)) {
            return Ok(true);
        }
        match self.local_device_idle.get().and_then(Option::as_ref) {
            // This is the original nullable mLocalDeviceIdleController branch, including the
            // interval before its phase-500 lookup, not a fabricated allowlist result.
            None => Ok(true),
            Some(controller) => controller
                .is_app_on_whitelist(app_id(uid))
                .map_err(|error| AlarmError::DeviceIdle(Arc::new(error))),
        }
    }

    /// Records the original phase-500 LocalServices.getService(DeviceIdleInternal) result.
    /// The complete onBootPhase ordering and other fields are not certified by this assignment.
    pub fn phase_500_device_idle_lookup(&self) {
        let _ = self
            .local_device_idle
            .set(crate::native_device_idle::DeviceIdleInternal::get());
    }

    /// Records the original AppStateTracker assignment before addListener is invoked.
    pub fn phase_500_app_state_tracker_lookup(
        &self,
        tracker: Arc<crate::native_appstate_tracker_device_idle::NativeAppStateTrackerDeviceIdleOwner>,
    ) {
        let _ = self.app_state_tracker.set(tracker);
    }

    /// Original phase-500 BatteryStatsInternal LocalServices lookup. The phase caller must
    /// invoke this after AppStandbyInternal.addListener, not during Alarm construction.
    pub fn phase_500_battery_stats_lookup(&self) {
        let _ = self
            .battery_stats_internal
            .set(crate::native_battery_stats_device_idle::NativeBatteryStatsDeviceIdleOwner::local_service());
    }

    /// Phase-500 suffix after the mLock-held Constants/AppOps/DeviceIdle/UsageStats/tracker,
    /// charging and clock work: register the AppOps watcher, then look up PermissionManager's
    /// candidate packages. Other phase-500 suffix consumers still need their original calls.
    pub fn phase_500_exact_alarm_tracking(self: &Arc<Self>) -> Result<(), AlarmError> {
        self.dependencies
            .permissions
            .start_watching_exact_alarm_mode(self.clone())?;
        self.refresh_exact_alarm_candidates()
    }

    /// Original `onUserStarting`: enqueue one Runnable on AlarmHandler. The candidate set and
    /// Package/AppOps state are read when that Runnable executes, not at the lifecycle call.
    pub fn on_user_starting(&self, user_id: i32) -> Result<(), AlarmError> {
        self.alarm_handler().post_user_starting(
            self.self_ref.upgrade().expect("Alarm owner is alive"),
            user_id,
        )
    }

    pub(crate) fn initialize_user_exact_alarm_modes(&self, user_id: i32) -> Result<(), AlarmError> {
        // mExactAlarmCandidates is replaced as one immutable set; the Java for-each captures
        // that reference once. ArraySet<Integer> hashes by value, hence ascending appId order.
        let candidates: Vec<i32> = self
            .lock_state()?
            .exact_alarm_candidates
            .iter()
            .copied()
            .collect();
        for app_id in candidates {
            let uid = user_id.wrapping_mul(100_000).wrapping_add(app_id);
            let manager = self
                .package_manager_internal
                .lock()
                .expect("Alarm PMI field")
                .clone()
                .ok_or_else(|| {
                    AlarmError::Package(Arc::new(binder::Status::new_exception_str(
                        binder::ExceptionCode::NULL_POINTER,
                        Some("Alarm PackageManagerInternal is null"),
                    )))
                })?;
            let package = manager
                .package_for_uid(uid)
                .map_err(|error| AlarmError::Package(Arc::new(error)))?;
            let Some(package) = package else { continue; };
            let mode = self
                .dependencies
                .permissions
                .schedule_exact_alarm_app_op(Some(&package), uid)?;
            let _serial = self.lock_serial();
            self.lock_state()?
                .last_op_schedule_exact_alarm
                .insert(uid, mode);
        }
        Ok(())
    }

    /// Validates and schedules one Binder `set` request under the captured caller identity.
    pub fn set(
        &self,
        caller: CallerIdentity,
        mut request: SetAlarmRequest,
    ) -> Result<(), AlarmError> {
        self.verify_calling_package(&caller)?;

        if request.interval_millis != 0 && request.direct_listener.is_some() {
            return Err(AlarmError::InvalidArgument(
                "Repeating alarms cannot use AlarmReceivers".to_owned(),
            ));
        }
        if request.work_source.is_some() {
            self.dependencies
                .permissions
                .enforce_update_device_stats(caller.clone())?;
        }

        if request.flags & FLAG_IDLE_UNTIL != 0 {
            if caller.uid != SYSTEM_UID {
                request.flags &= !FLAG_IDLE_UNTIL;
            } else {
                request.window_length_millis = 0;
            }
        }
        request.flags &= !(FLAG_WAKE_FROM_IDLE
            | FLAG_ALLOW_WHILE_IDLE_UNRESTRICTED
            | FLAG_ALLOW_WHILE_IDLE_COMPAT);

        let unrestricted = if request.work_source.is_some() {
            false
        } else if is_core_uid(caller.uid)
            || app_id(caller.uid) == app_id(self.system_ui_uid.load(Ordering::Relaxed))
        {
            true
        } else if let Some(tracker) = self.app_state_tracker.get() {
            tracker.is_uid_user_power_exempt(caller.uid)
        } else {
            false
        };
        if request.alarm_clock.is_some() {
            request.flags |= FLAG_WAKE_FROM_IDLE;
            request.window_length_millis = 0;
        } else if unrestricted {
            request.flags |= FLAG_ALLOW_WHILE_IDLE_UNRESTRICTED;
            request.flags &= !(FLAG_ALLOW_WHILE_IDLE | FLAG_PRIORITIZE);
        }

        let exact = request.window_length_millis == 0;
        let allow_while_idle = request.flags & FLAG_ALLOW_WHILE_IDLE != 0;
        let mut exact_reason = ExactAllowReason::NotApplicable;
        let mut idle_options = None;
        if request.flags & FLAG_PRIORITIZE != 0 {
            self.dependencies
                .permissions
                .enforce_schedule_prioritized_alarm(caller.clone())?;
            request.flags &= !FLAG_ALLOW_WHILE_IDLE;
            if exact {
                exact_reason = ExactAllowReason::Prioritized;
            }
        } else if exact || allow_while_idle {
            let change_enabled = self
                .dependencies
                .permissions
                .exact_alarm_change_enabled(Some(&caller.package_name), user_id(caller.uid))?;
            let listener = request.direct_listener.is_some();
            let (needs_permission, mut lower_quota) = if change_enabled {
                if listener {
                    if exact {
                        exact_reason = ExactAllowReason::Listener;
                    }
                    (false, allow_while_idle)
                } else {
                    (exact, !exact)
                }
            } else {
                if exact {
                    exact_reason = ExactAllowReason::Compat;
                }
                (false, allow_while_idle)
            };
            idle_options = if change_enabled {
                Some(self.idle_options_snapshot(if exact {
                    if request.alarm_clock.is_some() {
                        IdleOptions::WithForegroundServiceForAlarmClock
                    } else {
                        IdleOptions::WithForegroundService
                    }
                } else {
                    IdleOptions::WithoutForegroundService
                })?)
            } else if allow_while_idle || request.alarm_clock.is_some() {
                Some(self.idle_options_snapshot(IdleOptions::WithForegroundService)?)
            } else {
                None
            };

            if needs_permission {
                if self.has_use_exact_alarm_internal(&caller.package_name, caller.uid)? {
                    exact_reason = ExactAllowReason::UseExactPermission;
                } else if self
                    .has_schedule_exact_alarm_internal(&caller.package_name, caller.uid)?
                {
                    exact_reason = ExactAllowReason::ScheduleExactPermission;
                } else if self.exact_permission_exempt(caller.uid)? {
                    exact_reason = ExactAllowReason::PowerAllowlist;
                    idle_options = if allow_while_idle {
                        Some(self.idle_options_snapshot(IdleOptions::WithoutForegroundService)?)
                    } else {
                        None
                    };
                    lower_quota = allow_while_idle;
                } else {
                    return Err(AlarmError::Security(format!(
                        "Caller {} needs SCHEDULE_EXACT_ALARM or USE_EXACT_ALARM",
                        caller.package_name
                    )));
                }
            }
            if lower_quota {
                request.flags &= !FLAG_ALLOW_WHILE_IDLE;
                request.flags |= FLAG_ALLOW_WHILE_IDLE_COMPAT;
            }
        }
        if exact {
            request.flags |= FLAG_STANDALONE;
        }

        self.set_validated(caller, request, exact_reason, idle_options)
    }

    fn set_validated(
        &self,
        caller: CallerIdentity,
        mut request: SetAlarmRequest,
        exact_reason: ExactAllowReason,
        idle_options: Option<native_framework::native_pending_intent_client::PendingIntentOptions>,
    ) -> Result<(), AlarmError> {
        // Original setImpl logs and returns for both-null or both-present *after* the Binder
        // method's policy work, but before death-link, interval and alarm-type validation.
        if request.operation.is_some() == request.direct_listener.is_some() {
            native_log_output::warning(
                native_log_output::SYSTEM,
                "AlarmManager",
                "Alarms must either supply a PendingIntent or an AlarmReceiver",
            );
            return Ok(());
        }
        if let Some(ref listener) = request.direct_listener {
            if let Err(error) = self.listener_death_recipient().link(listener) {
                if error.is_remote_failure() {
                    native_log_output::warning(
                        native_log_output::SYSTEM,
                        "AlarmManager",
                        &format!(
                            "Dropping unreachable alarm listener {}",
                            request.listener_tag.as_deref().unwrap_or("null")
                        ),
                    );
                    return Ok(());
                }
                return Err(AlarmError::Delivery(error.to_string()));
            }
        }
        // Original setImpl does not add a finally-unlink around subsequent validation failures.
        let constants = self.lock_state()?.constants.clone();
        if request.interval_millis > 0 && request.interval_millis < constants.min_interval_millis {
            request.interval_millis = constants.min_interval_millis;
        } else if request.interval_millis > constants.max_interval_millis {
            request.interval_millis = constants.max_interval_millis;
        }
        // Type validation is inside setImpl, after listener link and interval normalization.
        let alarm_type = AlarmType::from_i32(request.alarm_type)?;
        if request.trigger_at_time_millis < 0 {
            request.trigger_at_time_millis = 0;
        }
        let now_elapsed = elapsed_realtime();
        let nominal = convert_to_elapsed(request.trigger_at_time_millis, alarm_type);
        let minimum = now_elapsed.wrapping_add(if is_core_uid(caller.uid) {
            0
        } else {
            constants.min_futurity_millis
        });
        let trigger_elapsed = nominal.max(minimum);
        match request.window_length_millis.cmp(&0) {
            std::cmp::Ordering::Less => {
                request.window_length_millis =
                    max_trigger_time(now_elapsed, trigger_elapsed, request.interval_millis)
                        .saturating_sub(trigger_elapsed);
            }
            std::cmp::Ordering::Greater => {
                let futurity = trigger_elapsed.saturating_sub(now_elapsed);
                let minimum_window =
                    (futurity.saturating_mul(3) / 4).min(constants.min_window_millis);
                request.window_length_millis = request.window_length_millis.min(DAY_MILLIS);
                if request.flags & FLAG_PRIORITIZE == 0
                    && request.window_length_millis < minimum_window
                    && !self.exact_permission_exempt(caller.uid)?
                    && self
                        .dependencies
                        .permissions
                        .minimum_window_change_enabled(&caller.package_name, user_id(caller.uid))?
                {
                    request.window_length_millis = minimum_window;
                }
            }
            std::cmp::Ordering::Equal => {}
        }

        // Original setImpl acquires mLock here, after input/clock/window normalization.
        let _serial = self.lock_serial();
        let mut state = self.lock_state()?;
        if state.alarms_per_uid.get(&caller.uid).copied().unwrap_or(0)
            >= constants.max_alarms_per_uid
            && caller.uid != SYSTEM_UID
        {
            return Err(AlarmError::IllegalState(format!(
                "Maximum concurrent alarm limit reached for uid {}",
                caller.uid
            )));
        }
        let id = state.allocate_alarm_id()?;
        drop(state);

        let target = match (request.operation.take(), request.direct_listener.take()) {
            (Some(operation), None) => {
                DeliveryTarget::PendingIntent(crate::native_alarm::PendingIntentTarget { operation })
            }
            (None, Some(listener)) => DeliveryTarget::DirectListener { listener },
            _ => unreachable!("setImpl exclusivity checked before validation"),
        };
        let alarm = Alarm::new(
            id,
            alarm_type,
            request.trigger_at_time_millis,
            trigger_elapsed,
            request.window_length_millis,
            request.interval_millis,
            target,
            request.listener_tag,
            request.work_source,
            request.flags,
            request.alarm_clock,
            caller.uid,
            caller.package_name,
            idle_options,
            exact_reason,
        )?;
        self.set_impl_locked(alarm, now_elapsed)
    }

    // Both new requests and recurrences use the original private overload chain. In
    // particular a recurrence must not bypass app-start policy, UID state or scheduled stats.
    fn set_impl_locked(&self, mut alarm: Alarm, now_elapsed: i64) -> Result<(), AlarmError> {
        // setImplLocked constructs Alarm (including PendingIntent metadata) before this check.
        if self
            .activity_manager_internal()?
            .is_app_start_mode_disabled(alarm.uid, &alarm.package_name)
            .map_err(|error| AlarmError::ActivityManager(Arc::new(error)))?
        {
            return Ok(());
        }
        let caller_process_state = self
            .activity_manager_internal()?
            .uid_process_state(alarm.uid);
        self.remove_with_reason(&alarm.target.capability(), RemovalReason::Undefined)?;
        // Original increment precedes setImplLocked(Alarm)'s external policy queries. Preserve
        // both reentrant observers and the already-incremented count if a later query throws.
        *self
            .lock_state()?
            .alarms_per_uid
            .entry(alarm.uid)
            .or_default() += 1;
        let facts = self.policy_facts(&alarm)?;
        let mut state = self.lock_state()?;
        let constants = state.constants.clone();
        let idle_until = state
            .pending_idle_until
            .and_then(|id| {
                state
                    .store
                    .as_list()
                    .into_iter()
                    .find(|present| present.id == id)
            })
            .map(|present| present.when_elapsed);
        let parole = state.app_standby_parole;
        state.policy.apply(
            &mut alarm,
            facts,
            &constants,
            now_elapsed,
            idle_until,
            parole,
        );
        let old_next_wake = state.next_wake_from_idle;
        self.install_idle_markers(&mut state, &mut alarm);
        let scheduled = crate::native_alarm::metrics::Scheduled::capture(&alarm);
        state.store.add(alarm);
        if old_next_wake != state.next_wake_from_idle {
            adjust_idle_until_for_next_wake(&mut state);
        }
        drop(state);
        self.reorder_all_policies(now_elapsed)?;
        let mut state = self.lock_state()?;
        let clock_changed = recompute_alarm_clocks(&mut state);
        self.reschedule_kernel(state)?;
        self.schedule_next_alarm_clock_changed(clock_changed)?;
        scheduled.push(caller_process_state);
        Ok(())
    }

    fn install_idle_markers(&self, state: &mut State, alarm: &mut Alarm) {
        if alarm.flags & FLAG_IDLE_UNTIL != 0 {
            let next_wake = state
                .next_wake_from_idle
                .and_then(|id| state.store.as_list().into_iter().find(|item| item.id == id))
                .map(|alarm| alarm.when_elapsed);
            adjust_idle_until_time(alarm, next_wake, &state.constants);
            state.pending_idle_until = Some(alarm.id);
        }
        if alarm.flags & FLAG_WAKE_FROM_IDLE != 0 {
            let replace = state
                .next_wake_from_idle
                .and_then(|id| state.store.as_list().into_iter().find(|item| item.id == id))
                .map_or(true, |current| current.when_elapsed > alarm.when_elapsed);
            if replace {
                state.next_wake_from_idle = Some(alarm.id);
            }
        }
    }

    /// Binder remove(operation, listener) retains the two independent nullable parameters and
    /// performs one original mLock-protected removal, including the both-present OR match.
    pub(crate) fn remove_pair(
        &self,
        operation: Option<binder::SpIBinder>,
        listener: Option<binder::SpIBinder>,
    ) -> Result<(), AlarmError> {
        if operation.is_none() && listener.is_none() {
            native_log_output::warning_record(
                native_log_output::SYSTEM,
                "AlarmManager",
                "remove() with no intent or listener",
            );
            return Ok(());
        }
        let _serial = self.lock_serial();
        let operation = operation.map(DeliveryIdentity::PendingIntent);
        let listener = listener.map(DeliveryIdentity::Listener);
        let operation = &operation;
        let listener = &listener;
        self.remove_where_serialized(
            move |alarm| {
                operation
                    .as_ref()
                    .map_or(false, |capability| alarm.matches_capability(capability))
                    || listener
                        .as_ref()
                        .map_or(false, |capability| alarm.matches_capability(capability))
            },
            RemovalReason::AlarmCancelled,
        )
    }

    fn remove_with_reason(
        &self,
        capability: &DeliveryIdentity,
        reason: RemovalReason,
    ) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        self.remove_where_serialized(|alarm| alarm.matches_capability(capability), reason)
    }

    /// Implements Binder `removeAll` for the verified calling package.
    pub fn remove_all_for_package(&self, caller: CallerIdentity) -> Result<(), AlarmError> {
        if caller.uid == SYSTEM_UID {
            native_log_wtf::wtf_stack(
                native_log_wtf::SYSTEM,
                "AlarmManager",
                &format!(
                    "Attempt to remove all alarms from the system uid package: {}",
                    caller.package_name
                ),
            );
            return Ok(());
        }
        self.verify_calling_package(&caller)?;
        let _serial = self.lock_serial();
        self.remove_where_serialized(
            |alarm| {
                alarm.creator_uid == caller.uid
                    && alarm.matches_source_package(&caller.package_name)
            },
            RemovalReason::AlarmCancelled,
        )
    }

    /// Removes alarms after an app UID is force-stopped or its data is cleared.
    pub fn remove_for_uid(&self, uid: i32) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        if uid == SYSTEM_UID {
            return Ok(());
        }
        self.remove_where_serialized(|alarm| alarm.uid == uid, RemovalReason::DataCleared)
    }

    /// Removes alarms and policy history for a removed non-system user.
    pub fn remove_for_user(&self, user: i32) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        if user == USER_SYSTEM {
            native_log_output::warning_record(
                native_log_output::SYSTEM,
                "AlarmManager",
                "Ignoring attempt to remove system-user state!",
            );
            return Ok(());
        }
        self.remove_where_serialized(|alarm| user_id(alarm.uid) == user, RemovalReason::Undefined)?;
        let mut state = self.lock_state()?;
        state.policy.remove_user_priority(user);
        state.removal_history.retain(|uid, _| user_id(*uid) != user);
        state
            .last_op_schedule_exact_alarm
            .retain(|uid, _| user_id(*uid) != user);
        Ok(())
    }

    fn remove_where_serialized(
        &self,
        predicate: impl Fn(&Alarm) -> bool + Copy,
        reason: RemovalReason,
    ) -> Result<(), AlarmError> {
        self.remove_where_fallible_serialized(|alarm| Ok(predicate(alarm)), reason)
    }

    fn remove_where_fallible_serialized(
        &self,
        predicate: impl Fn(&Alarm) -> Result<bool, AlarmError> + Copy,
        reason: RemovalReason,
    ) -> Result<(), AlarmError> {
        let clocks = ClockSnapshot::read();
        // The caller retains the original reentrant mLock. Predicates may enter RuntimeInit
        // (cached-listener WTF); never invoke them while holding the short field-borrow mutex.
        // Preserve LazyAlarmStore tail-first, SparseArray reverse and ArrayList reverse order.
        let candidates = {
            let state = self.lock_state()?;
            let mut candidates = state.store.as_list();
            for alarms in state.pending_background.values().rev() {
                candidates.extend(alarms.iter().rev().cloned());
            }
            candidates.extend(state.pending_nonwakeup.iter().rev().cloned());
            candidates
        };
        let mut removed = Vec::new();
        let mut removed_from_store = false;
        for alarm in candidates {
            if !predicate(&alarm)? {
                continue;
            }
            let mut state = self.lock_state()?;
            // IDs identify the existing Alarm records, not listener/PendingIntent identities.
            // A reentrant callback must not cause us to remove a newly scheduled replacement.
            let scheduled = state.store.remove_where(|present| present.id == alarm.id);
            removed_from_store |= !scheduled.is_empty();
            removed.extend(scheduled);
            for alarms in state.pending_background.values_mut().rev() {
                if let Some(index) = alarms.iter().position(|present| present.id == alarm.id) {
                    removed.push(alarms.remove(index));
                }
            }
            if let Some(index) = state
                .pending_nonwakeup
                .iter()
                .position(|present| present.id == alarm.id)
            {
                removed.push(state.pending_nonwakeup.remove(index));
            }
        }
        let mut state = self.lock_state()?;
        state
            .pending_background
            .retain(|_, alarms| !alarms.is_empty());
        drop(state);
        for alarm in &removed {
            self.lock_state()?.decrement_count(alarm.uid);
            if let DeliveryTarget::DirectListener { listener } = &alarm.target {
                self.listener_death_recipient()
                    .unlink(listener)
                    .map_err(|error| AlarmError::Delivery(error.to_string()))?;
            }
            if matches!(reason, RemovalReason::Undefined) {
                continue;
            }
            {
                let mut state = self.lock_state()?;
                let history = state
                    .removal_history
                    .entry(alarm.uid)
                    .or_insert_with(|| VecDeque::with_capacity(10));
                if history.len() == 10 {
                    history.pop_front();
                }
                history.push_back(RemovedAlarm::new(alarm, reason, clocks));
            }
            // Original callback follows history append and precedes idle/kernel updates.
            if self.lock_state()?.constants.tare_enabled {
                return Err(AlarmError::IllegalState(
                    "Alarm TARE ON bill/listener/cache unregister path is unfinished".to_owned()));
            }
        }
        if !removed_from_store {
            return Ok(());
        }

        // Marker references outlive removal from the store. Resolve their same records, including
        // just-removed ones, without invoking the predicate under the field-borrow mutex.
        let marker = |id: Option<u64>| -> Result<Option<Alarm>, AlarmError> {
            let Some(id) = id else { return Ok(None); };
            Ok(self
                .lock_state()?
                .store
                .as_list()
                .into_iter()
                .find(|alarm| alarm.id == id)
                .or_else(|| removed.iter().find(|alarm| alarm.id == id).cloned()))
        };
        let idle_id = self.lock_state()?.pending_idle_until;
        let mut idle_updated = false;
        if marker(idle_id)?
            .as_ref()
            .map(predicate)
            .transpose()?
            .unwrap_or(false)
        {
            self.lock_state()?.pending_idle_until = None;
            idle_updated = true;
        }
        let wake_id = self.lock_state()?.next_wake_from_idle;
        if marker(wake_id)?
            .as_ref()
            .map(predicate)
            .transpose()?
            .unwrap_or(false)
        {
            let mut state = self.lock_state()?;
            state.next_wake_from_idle = state
                .store
                .as_list()
                .into_iter()
                .find(|alarm| alarm.flags & FLAG_WAKE_FROM_IDLE != 0)
                .map(|alarm| alarm.id);
            if state.pending_idle_until.is_some() {
                idle_updated |= adjust_idle_until_for_next_wake(&mut state);
            }
        }
        let mut state = self.lock_state()?;
        if idle_updated {
            let idle_id = state.pending_idle_until;
            let idle_time = idle_id
                .and_then(|id| {
                    state
                        .store
                        .as_list()
                        .into_iter()
                        .find(|alarm| alarm.id == id)
                })
                .map(|alarm| alarm.when_elapsed);
            let constants = state.constants.clone();
            let State { policy, store, .. } = &mut *state;
            store.update_deliveries(|alarm| {
                let old = (alarm.when_elapsed, alarm.max_when_elapsed);
                policy.apply_device_idle(
                    alarm,
                    &constants,
                    elapsed_realtime(),
                    if Some(alarm.id) == idle_id {
                        None
                    } else {
                        idle_time
                    },
                );
                old != (alarm.when_elapsed, alarm.max_when_elapsed)
            });
        }
        self.reschedule_kernel(state)?;
        let mut state = self.lock_state()?;
        let clock_changed = recompute_alarm_clocks(&mut state);
        drop(state);
        self.schedule_next_alarm_clock_changed(clock_changed)
    }

    /// Original bounded removal-history values for the owner dump path; not runtime verification.
    pub fn removal_history(&self) -> Result<BTreeMap<i32, Vec<RemovedAlarm>>, AlarmError> {
        let _serial = self.lock_serial();
        Ok(self
            .lock_state()?
            .removal_history
            .iter()
            .map(|(uid, entries)| (*uid, entries.iter().cloned().collect()))
            .collect())
    }

    fn reschedule_kernel(&self, state: MutexGuard<'_, State>) -> Result<(), AlarmError> {
        let mut next_wakeup = 0;
        let mut next_nonwakeup = 0;
        if !state.store.is_empty() {
            next_wakeup = state.store.next_wakeup_delivery_time();
            let first = state.store.next_delivery_time();
            next_nonwakeup = if first != next_wakeup { first } else { 0 };
        }
        if !state.pending_nonwakeup.is_empty()
            && (next_nonwakeup == 0 || state.next_nonwakeup_delivery < next_nonwakeup)
        {
            next_nonwakeup = state.next_nonwakeup_delivery;
        }
        // Keep the caller's reentrant mLock, but release field borrows before setAlarm's WTF.
        drop(state);
        if next_wakeup != 0 {
            self.set_locked(AlarmType::ElapsedRealtimeWakeup, next_wakeup)?;
        }
        if next_nonwakeup != 0 {
            self.set_locked(AlarmType::ElapsedRealtime, next_nonwakeup)?;
        }
        Ok(())
    }

    fn set_locked(&self, alarm_type: AlarmType, when: i64) -> Result<(), AlarmError> {
        if let Some(kernel) = self.kernel.get().and_then(Option::as_ref) {
            let result = kernel.set(alarm_type, when);
            if result != 0 {
                let now = elapsed_realtime();
                let millis = when.max(0);
                native_log_wtf::wtf(
                    native_log_wtf::SYSTEM,
                    "AlarmManager",
                    &format!(
                        "Unable to set kernel alarm, now={} type={} @ ({},{}), ret = {} = {}",
                        now,
                        alarm_type as i32,
                        millis / 1000,
                        (millis % 1000) * 1_000_000,
                        result,
                        crate::native_alarm::kernel::error_string(result)
                    ),
                    None,
                );
            }
            Ok(())
        } else {
            self.alarm_handler()
                .set_alarm_event(self.self_ref.upgrade().expect("Alarm owner is alive"), when)
        }
    }

    /// Returns the next wake-from-idle elapsed time, or i64::MAX when absent.
    pub fn get_next_wake_from_idle_time(&self) -> Result<i64, AlarmError> {
        let _serial = self.lock_serial();
        let state = self.lock_state()?;
        Ok(state
            .next_wake_from_idle
            .and_then(|id| {
                state
                    .store
                    .as_list()
                    .into_iter()
                    .find(|alarm| alarm.id == id)
            })
            .map_or(i64::MAX, |alarm| alarm.when_elapsed))
    }

    /// Registers an AlarmManagerInternal observer for broadcast in-flight changes.
    pub fn register_in_flight_listener(
        &self,
        listener: Arc<dyn AlarmInFlightListener>,
    ) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        self.lock_state()?.in_flight_listeners.push(listener);
        Ok(())
    }

    /// Returns whether exact-alarm access elevates this package's standby bucket.
    pub fn should_get_bucket_elevation(&self, package: &str, uid: i32) -> Result<bool, AlarmError> {
        if self.has_use_exact_alarm_internal(package, uid)? {
            return Ok(true);
        }
        Ok(!self
            .dependencies
            .permissions
            .schedule_exact_does_not_elevate_bucket(package, user_id(uid))?
            && self.has_schedule_exact_alarm_internal(package, uid)?)
    }

    /// Returns whether an idle-until alarm currently gates ordinary alarms.
    pub fn is_idling(&self) -> Result<bool, AlarmError> {
        let _serial = self.lock_serial();
        Ok(self.lock_state()?.pending_idle_until.is_some())
    }

    fn next_alarm_clock(&self, user: i32) -> Result<Option<AlarmClockInfo>, AlarmError> {
        let _serial = self.lock_serial();
        Ok(self
            .lock_state()?
            .next_alarm_clock_for_user
            .get(&user)
            .cloned())
    }

    /// Resolves incoming-user permissions and returns that user's next alarm clock.
    pub fn next_alarm_clock_for_caller(
        &self,
        caller: CallerIdentity,
        requested_user: i32,
    ) -> Result<Option<AlarmClockInfo>, AlarmError> {
        let user = self
            .activity_manager_internal()?
            .handle_incoming_user(caller.pid, caller.uid, requested_user)
            .map_err(|error| AlarmError::ActivityManager(Arc::new(error)))?;
        self.next_alarm_clock(user)
    }

    /// Enforces `DUMP` and returns the current AlarmManager configuration version.
    pub fn config_version(&self, caller: CallerIdentity) -> Result<i32, AlarmError> {
        self.dependencies.permissions.enforce_dump(caller)?;
        Ok(self.lock_state()?.constants.version)
    }

    /// Implements the package-scoped `canScheduleExactAlarms` Binder query.
    pub fn can_schedule_exact_alarms(&self, caller: CallerIdentity) -> Result<bool, AlarmError> {
        let user = user_id(caller.uid);
        let package_uid = self.package_uid(&caller.package_name, user, 0)?;
        if package_uid != Some(caller.uid) {
            return Err(AlarmError::Security(format!(
                "Uid {} cannot query canScheduleExactAlarms for package {}",
                caller.uid, caller.package_name
            )));
        }
        if !self
            .dependencies
            .permissions
            .exact_alarm_change_enabled(Some(&caller.package_name), user)?
        {
            return Ok(true);
        }
        Ok(self.exact_permission_exempt(caller.uid)?
            || self.has_schedule_exact_alarm_internal(&caller.package_name, caller.uid)?
            || self.has_use_exact_alarm_internal(&caller.package_name, caller.uid)?)
    }

    /// Implements the privileged package/user exact-alarm access query.
    pub fn has_schedule_exact_alarm(
        &self,
        caller: CallerIdentity,
        package: Option<&str>,
        user: i32,
    ) -> Result<bool, AlarmError> {
        if user_id(caller.uid) != user {
            self.dependencies
                .permissions
                .enforce_interact_across_users_full(caller.clone())?;
        }
        // PackageManagerInternal.getPackageUidInternal(null) returns INVALID_UID; do not
        // substitute the literal package name "null", which could be a real installed package.
        let uid = package
            .map(|package| self.package_uid(package, user, 0))
            .transpose()?
            .flatten();
        if caller.uid != uid.unwrap_or(-1) && !is_core_uid(caller.uid) {
            return Err(AlarmError::Security(format!(
                "Uid {} cannot query hasScheduleExactAlarm for package {}",
                caller.uid,
                package.unwrap_or("null")
            )));
        }
        match (package, uid.filter(|uid| *uid > 0)) {
            (Some(package), Some(uid)) => self.has_schedule_exact_alarm_internal(package, uid),
            _ => Ok(false),
        }
    }

    /// Original candidate refresh: only the completed immutable set replaces the old snapshot.
    pub fn refresh_exact_alarm_candidates(&self) -> Result<(), AlarmError> {
        let packages = self
            .dependencies
            .permissions
            .schedule_exact_alarm_packages()?;
        let mut candidates = BTreeSet::new();
        for package in packages {
            let uid = self.package_uid(&package, USER_SYSTEM, 0x0040_0000)?;
            if let Some(uid) = uid.filter(|uid| *uid > 0) {
                candidates.insert(app_id(uid));
            }
        }
        self.lock_state()?.exact_alarm_candidates = candidates;
        Ok(())
    }

    /// Receives one AppOps-owned `OP_SCHEDULE_EXACT_ALARM` watcher callback. The AppOps
    /// ActivityManager Handler already selected the watcher and cleared its Binder identity;
    /// only message 8 is deferred to Alarm's original Handler on a permission loss.
    pub fn on_exact_alarm_app_op_changed(
        &self,
        uid: i32,
        package: Option<&str>,
    ) -> Result<(), AlarmError> {
        let user = user_id(uid);
        if !self
            .dependencies
            .permissions
            .exact_alarm_change_enabled(package, user)?
        {
            return Ok(());
        }
        if self.has_use_exact_alarm_internal_nullable(package, uid)? {
            return Ok(());
        }
        if !self
            .lock_state()?
            .exact_alarm_candidates
            .contains(&app_id(uid))
        {
            return Ok(());
        }

        let new_mode = self
            .dependencies
            .permissions
            .schedule_exact_alarm_app_op(package, uid)?;
        // The static catalog lookup is done outside mLock; no cross-owner call retains it.
        let default_mode = self
            .dependencies
            .permissions
            .schedule_exact_alarm_default_app_op()?;
        let old_mode = self
            .lock_state()?
            .last_op_schedule_exact_alarm
            .insert(uid, new_mode)
            .unwrap_or(default_mode);
        if old_mode == new_mode {
            return Ok(());
        }

        let denied_by_default = self
            .dependencies
            .permissions
            .schedule_exact_denied_by_default(package, user)?;
        let default_permission = if denied_by_default {
            self.dependencies
                .permissions
                .schedule_exact_alarm_permission_check(uid)?
        } else {
            !match package {
                Some(name) => self
                    .lock_state()?
                    .constants
                    .exact_alarm_deny_list
                    .contains(name),
                None => false,
            }
        };
        let effective = |mode: i32| {
            if mode == 3 {
                default_permission
            } else {
                mode == 0
            }
        };
        match (effective(old_mode), effective(new_mode)) {
            (true, false) => self.post_alarm_message(
                crate::native_alarm::handler::AlarmMessage::RemoveExactAlarms(uid, package.map(str::to_owned)),
                0,
            ),
            (false, true) => self.exact_alarm_permission_granted(package, user),
            _ => Ok(()),
        }
    }

    fn has_use_exact_alarm_internal(&self, package: &str, uid: i32) -> Result<bool, AlarmError> {
        self.has_use_exact_alarm_internal_nullable(Some(package), uid)
    }

    fn has_use_exact_alarm_internal_nullable(
        &self,
        package: Option<&str>,
        uid: i32,
    ) -> Result<bool, AlarmError> {
        Ok(self
            .dependencies
            .permissions
            .use_exact_alarm_enabled(package, user_id(uid))?
            && self
                .dependencies
                .permissions
                .use_exact_alarm_preflight(package, uid)?)
    }

    fn has_schedule_exact_alarm_internal(
        &self,
        package: &str,
        uid: i32,
    ) -> Result<bool, AlarmError> {
        let start = native_framework::native_stat_logger::get_time();
        // Only short field reads; no Android mLock and no cached AppOps result. The original
        // candidate and deny-list snapshots may change between their respective reads.
        let candidate = self
            .lock_state()?
            .exact_alarm_candidates
            .contains(&app_id(uid));
        let allowed = if !candidate
            || !self
                .dependencies
                .permissions
                .exact_alarm_change_enabled(Some(package), user_id(uid))?
        {
            false
        } else if self
            .dependencies
            .permissions
            .schedule_exact_denied_by_default(Some(package), user_id(uid))?
        {
            self.dependencies
                .permissions
                .schedule_exact_alarm_preflight(package, uid)?
        } else {
            match self
                .dependencies
                .permissions
                .schedule_exact_alarm_app_op(Some(package), uid)?
            {
                3 => !self
                    .lock_state()?
                    .constants
                    .exact_alarm_deny_list
                    .contains(package), // MODE_DEFAULT
                mode => mode == 0, // MODE_ALLOWED
            }
        };
        self.stat_logger.log_duration_stat(1, start).map_err(AlarmError::Original)?;
        Ok(allowed)
    }

    /// Package receiver's original message 11; no coalescing or inline permission query.
    pub fn post_refresh_exact_alarm_candidates(&self) -> Result<(), AlarmError> {
        self.post_alarm_message(crate::native_alarm::handler::AlarmMessage::RefreshExactAlarmCandidates, 0)
    }

    /// Package receiver's original message 13 follows message 11 on this same Handler.
    pub fn post_check_exact_alarm_permission_on_update(
        &self,
        uid: i32,
        package: String,
    ) -> Result<(), AlarmError> {
        self.post_alarm_message(
            crate::native_alarm::handler::AlarmMessage::CheckExactAlarmPermissionOnUpdate(uid, package),
            0,
        )
    }

    /// Enforces `SET_TIME` and forwards a Binder wall-time request.
    pub fn set_time(&self, caller: CallerIdentity, millis: i64) -> Result<bool, AlarmError> {
        self.dependencies.permissions.enforce_set_time(caller)?;
        self.set_time_internal(
            millis,
            crate::native_system_clock_time::TIME_CONFIDENCE_HIGH,
            "AlarmManager.setTime() called",
        )?;
        Ok(true)
    }

    /// Forwards a trusted AlarmManagerInternal wall-time suggestion.
    pub fn set_time_internal(
        &self,
        millis: i64,
        confidence: i32,
        log: &str,
    ) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        let _old_time = current_time_millis();
        crate::native_system_clock_time::set_time_and_confidence(millis, confidence, log);
        // Android 14 KERNEL_TIME_ZONE_SYNC_ENABLED is false. The original always succeeds here
        // even when setting the RTC failed after the system clock was already updated.
        Ok(())
    }

    /// Enforces `SET_TIME_ZONE` and forwards a Binder time-zone request.
    pub fn set_time_zone(&self, caller: CallerIdentity, zone: &str) -> Result<(), AlarmError> {
        self.dependencies
            .permissions
            .enforce_set_time_zone(caller)?;
        // Only the Binder entry clears identity, after enforcing the original caller permission.
        // The guard restores it on both normal return and failure; LocalService does not clear it.
        let _identity = native_binder_process::BinderCallingIdentity::clear();
        self.set_time_zone_internal(zone, 100, "AlarmManager.setTimeZone() called")
    }

    /// Forwards a trusted AlarmManagerInternal time-zone suggestion.
    pub fn set_time_zone_internal(
        &self,
        zone: &str,
        confidence: i32,
        log: &str,
    ) -> Result<(), AlarmError> {
        if zone.is_empty() {
            return Ok(());
        }
        let new_zone =
            native_time_zone::TimeZone::get(&zone.to_utf16_vec())
                .map_err(|e| AlarmError::TimeZone(crate::native_alarm::TimeZoneFailure::factory(e)))?;
        let changed = {
            let _time_zone_serial = self.time_zone_serial.lock();
            // SystemTimeZone validates the caller's ID, not getTimeZone's GMT fallback.
            // KERNEL_TIME_ZONE_SYNC_ENABLED is false in Android 14's original source.
            crate::native_system_time_zone::set(zone, confidence, log)
                .map_err(|e| AlarmError::TimeZone(crate::native_alarm::TimeZoneFailure::system(e)))?
        };
        // This occurs for unchanged/rejected IDs too, and outside the service's this monitor.
        native_time_zone::clear_default();
        if changed {
            self.schedule_date_changed()?;
            let zone_id = new_zone.id();
            self.send_time_broadcast("android.intent.action.TIMEZONE_CHANGED", Some(zone_id), 204)?;
        }
        Ok(())
    }

    pub(crate) fn run_alarm_thread(
        self: &Arc<Self>,
        counters: &crate::native_alarm::alarm_thread::Counters,
    ) -> Result<(), AlarmError> {
        let kernel = self.kernel.get().and_then(Option::as_ref).ok_or_else(|| {
            AlarmError::IllegalState(
                "AlarmThread must not be started without an alarm driver".to_owned(),
            )
        })?;
        loop {
            let mask = kernel.wait();
            self.process_kernel_event(mask, counters)?;
        }
    }

    /// Actual driver fact for the original onStart conditional thread creation, not readiness.
    pub fn is_alarm_driver_present(&self) -> bool {
        self.kernel.get().and_then(Option::as_ref).is_some()
    }

    /// Original onStart thread and AMI lookup, AFTER UninstallReceiver and before publication.
    /// # Safety
    /// All original preceding onStart operations and the shared Runtime's parent/uncaught
    /// initialization must be complete. This does not certify that the unfinished lifecycle ran.
    pub(crate) unsafe fn on_start_thread_and_activity_manager(
        self: &Arc<Self>,
    ) -> Result<(), crate::native_alarm::AlarmThreadStartFailure> {
        {
            let _serial = self.lock_serial();
            crate::native_alarm::alarm_thread::start(self.clone())?;
        }
        // Original lookup is outside mLock, including the no-driver branch. Null remains a
        // nullable field, not a reason to publish a substitute or add a readiness check here.
        let manager = ActivityManagerInternal::get();
        let previous = std::mem::replace(
            &mut *self
                .activity_manager_internal
                .lock()
                .expect("Alarm AMI field"),
            manager,
        );
        drop(previous);
        Ok(())
    }

    fn activity_manager_internal(
        &self,
    ) -> Result<ActivityManagerInternal, AlarmError> {
        self.activity_manager_internal
            .lock()
            .expect("Alarm AMI field")
            .clone()
            .ok_or_else(|| {
                AlarmError::ActivityManager(Arc::new(binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("Alarm ActivityManagerInternal is null"),
                )))
            })
    }

    fn package_uid(&self, package: &str, user: i32, flags: i64) -> Result<Option<i32>, AlarmError> {
        let manager = self
            .package_manager_internal
            .lock()
            .expect("Alarm PMI field")
            .clone()
            .ok_or_else(|| {
                AlarmError::Package(Arc::new(binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("Alarm PackageManagerInternal is null"),
                )))
            })?;
        let uid = manager
            .package_uid(&package.to_utf16_vec(), flags, user)
            .map_err(|error| AlarmError::Package(Arc::new(error)))?;
        Ok((uid != -1).then_some(uid))
    }

    /// Original onStart prefix through Clock/Charging/Interactive/Uninstall receiver creation.
    /// The AlarmThread, AMI lookup and publication still follow; phase 500 remains unfinished.
    pub(crate) fn on_start_clock_and_state_receivers(self: &Arc<Self>) -> Result<(), AlarmError> {
        use native_framework::native_pending_intent_client::{
            PendingIntentCreateRequest, PendingIntentItem, PendingIntentOptions, FLAG_IMMUTABLE,
        };
        let framework = &self.dependencies.framework;
        // Injector.init is first; a missing driver is the original no-driver branch, not an
        // error or an additional readiness condition. Keep the result until owner destruction.
        self.kernel
            .get_or_init(|| KernelAlarmBackend::open().map(Arc::new));
        self.options
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .restrict_bal_on_start();
        self._metrics.get_or_init(|| {
            crate::native_alarm::metrics::MetricsHelper::new(framework.application_context(), self.serial.clone())
        });
        self.listener_death.get_or_init(|| {
            // The anonymous Java DeathRecipient retains its outer AlarmManagerService.
            // This callback is process-lifetime, like the original mListenerDeathRecipient.
            let owner = self.clone();
            native_framework::native_binder_death::BinderDeathRecipient::new(
                move |who| -> native_framework::native_binder_death::DeathCallbackResult {
                    if let Some(who) = who {
                        owner.listener_died(&who)?;
                    }
                    Ok(())
                },
            )
        });
        let _serial = self.lock_serial();
        // The Handler and Constants constructor are the first operations under mLock.
        let handler = crate::native_alarm::handler::AlarmHandler::new()?;
        let _ = self.handler.set(handler);
        let allowlist_duration = self
            .lock_state()?
            .constants
            .allow_while_idle_whitelist_duration_millis;
        self.options
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .update_allowlist_duration(allowlist_duration);
        crate::native_system_clock_time::initialize_if_required().map_err(AlarmError::ClockTime)?;
        // Original onStart obtains this only AFTER initializeTimeIfRequired, before tick/date.
        let package_manager = native_package_manager_internal_client::PackageManagerInternal::get();
        let previous = std::mem::replace(
            &mut *self
                .package_manager_internal
                .lock()
                .expect("Alarm PMI field"),
            package_manager.clone(),
        );
        drop(previous);
        // Retain the original field before querying; resource/query failures do not undo it.
        let package_manager = package_manager.ok_or_else(|| {
            AlarmError::Package(Arc::new(binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("Alarm PackageManagerInternal is null"),
            )))
        })?;
        let component = package_manager
            .system_ui_service_component()
            .map_err(|error| {
                AlarmError::Resources(crate::native_alarm::model::AlarmResourceFailure(Arc::new(error)))
            })?
            .ok_or_else(|| {
                AlarmError::Package(Arc::new(binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("SystemUI service component is null"),
                )))
            })?;
        let system_ui_uid = package_manager
            .package_uid(component.package_utf16(), 0x0010_0000, USER_SYSTEM)
            .map_err(|error| AlarmError::Package(Arc::new(error)))?;
        self.system_ui_uid.store(system_ui_uid, Ordering::Relaxed);
        if system_ui_uid <= 0 {
            native_log_wtf::wtf(
                native_log_wtf::SYSTEM,
                "AlarmManager",
                "SysUI package not found!",
                None,
            );
        }
        // Injector.getAlarmWakeLock: use this Context's cached Framework manager. Construction
        // creates only a token; the service acquires it on the first actual in-flight alarm.
        let power = framework
            .application_context()
            .power_manager()
            .map_err(|error| AlarmError::Power(Arc::new(error)))?
            .ok_or_else(|| {
                AlarmError::IllegalState("NullPointerException: Alarm PowerManager".into())
            })?;
        let wake_lock = power
            .new_wake_lock(1, "*alarm*")
            .map_err(|error| AlarmError::Power(Arc::new(error)))?;
        let previous = self
            .wake_lock
            .lock()
            .expect("Alarm wakelock field")
            .replace(Arc::new(wake_lock));
        drop(previous); // A finalizer/service release must not run under the Rust field borrow.
        let mut tick_intent = native_intent::Intent::with_action("android.intent.action.TIME_TICK");
        tick_intent.flags = 0x4000_0000 | 0x1000_0000 | 0x0020_0000;
        let mut options = native_framework::native_broadcast_options::BroadcastOptions::make_basic();
        options
            .set_delivery_group_policy(
                native_framework::native_broadcast_options::DELIVERY_GROUP_POLICY_MOST_RECENT,
            )
            .set_deferral_policy(native_framework::native_broadcast_options::DEFERRAL_POLICY_UNTIL_ACTIVE);
        let options = options
            .snapshot()
            .map_err(|error| AlarmError::IllegalState(error.to_string()))?;
        let trigger = native_alarm_listener_aidl::aidl::android::app::IAlarmListener::BnAlarmListener::new_binder(
            crate::native_alarm::listener::TimeTickListener(self.clone()), binder::BinderFeatures::default());
        self.lock_state()?.time_tick = Some(TimeTick {
            intent: tick_intent,
            options: options.into(),
            trigger,
        });
        let mut intent = native_intent::Intent::with_action("android.intent.action.DATE_CHANGED");
        intent.flags = 0x2000_0000 | 0x0020_0000; // REPLACE_PENDING | VISIBLE_TO_INSTANT_APPS
                                                  // Original source spells this FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT, whose value
                                                  // is PendingIntent.FLAG_IMMUTABLE (0x04000000), not an additional Intent flag.
                                                  // System Context: package android, null attribution tag. This Intent has no data/type,
                                                  // extras, ClipData or descriptors: resolveType/prepareToLeaveProcess need no adapter.
                                                  // PendingIntent.getBroadcastAsUser reaches AMS only here, after clock, wake lock,
                                                  // tick-listener and Intent construction; no host-side eager manager lookup.
        let pending_intents = native_framework::native_pending_intent_client::NativePendingIntentManager::connect()
            .map_err(AlarmError::PendingIntent)?;
        let sender = pending_intents
            .get(PendingIntentCreateRequest {
                kind: PendingIntentKind::Broadcast,
                package_name: "android".to_owned(),
                feature_id: None,
                activity_token: None,
                result_who: None,
                request_code: 0,
                intents: vec![PendingIntentItem {
                    intent,
                    owner_payload: Vec::new(),
                    resolved_type: None,
                }],
                flags: FLAG_IMMUTABLE,
                options: PendingIntentOptions::default(),
                user_id: -1,
            })
            .map_err(AlarmError::PendingIntent)?;
        self.lock_state()?.date_change_sender = sender;
        let mut filter = native_intent::IntentFilter::default();
        filter.add_action("android.intent.action.DATE_CHANGED");
        let (receiver, _sticky) = framework
            .register_receiver(
                Some(Box::new(ClockReceiver(self.clone()))),
                native_framework::native_activity_thread_runtime::ReceiverRegistrationSpec {
                    filter,
                    package_name: "android".to_owned(),
                    feature_id: None,
                    receiver_id: None,
                    required_permission: None,
                    user_id: framework.application_context().user_id() as i32,
                    flags: 0,
                },
            )
            .map_err(|error| match error {
                native_framework::native_activity_thread_runtime::ContextReceiverError::Original(original) => {
                    AlarmError::Original(original)
                }
                native_framework::native_activity_thread_runtime::ContextReceiverError::Framework(status) => {
                    AlarmError::Receiver(Arc::new(status))
                }
                native_framework::native_activity_thread_runtime::ContextReceiverError::Native(message) => {
                    AlarmError::Delivery(message)
                }
            })?;
        // Context/LoadedApk owns registration until explicit unregister or process death.
        // Dropping a temporary facade must not unregister this original process-lifetime receiver.
        self.lock_state()?.clock_receiver = receiver;
        let mut charging = native_intent::IntentFilter::default();
        charging.add_action("android.os.action.CHARGING");
        charging.add_action("android.os.action.DISCHARGING");
        self.register_state_receiver(Box::new(ChargingReceiver(self.clone())), charging)?;
        let mut interactive = native_intent::IntentFilter::default();
        interactive.add_action("android.intent.action.SCREEN_OFF");
        interactive.add_action("android.intent.action.SCREEN_ON");
        interactive.priority = 1000; // IntentFilter.SYSTEM_HIGH_PRIORITY
        self.register_state_receiver(
            Box::new(InteractiveStateReceiver(self.clone())),
            interactive,
        )?;
        self.register_uninstall_receiver()?;
        // Driver Thread, AMI and publication still follow in onStart;
        // this segment is not a replacement for that unfinished lifecycle.
        Ok(())
    }

    fn register_uninstall_receiver(self: &Arc<Self>) -> Result<(), AlarmError> {
        let framework = &self.dependencies.framework;
        // One original receiver/LoadedApk dispatcher for BOTH all-user filters. Context retains
        // accepted filters and the dispatcher even if the second registration throws.
        let receiver = framework.broadcast_receiver(Box::new(UninstallReceiver(self.clone())));
        let mut packages = native_intent::IntentFilter::default();
        for action in [
            "PACKAGE_REMOVED",
            "PACKAGE_ADDED",
            "PACKAGE_RESTARTED",
            "QUERY_PACKAGE_RESTART",
        ] {
            packages.add_action(format!("android.intent.action.{action}"));
        }
        packages.schemes.push("package".to_owned());
        let register = |filter| -> Result<(), AlarmError> {
            receiver
                .register_filter(native_framework::native_activity_thread_runtime::ReceiverRegistrationSpec {
                    filter,
                    package_name: "android".into(),
                    feature_id: None,
                    receiver_id: None,
                    required_permission: None,
                    user_id: -1,
                    flags: 0,
                })
                .map_err(|error| match error {
                    native_framework::native_activity_thread_runtime::ContextReceiverError::Original(original) => {
                        AlarmError::Original(original)
                    }
                    native_framework::native_activity_thread_runtime::ContextReceiverError::Framework(status) => {
                        AlarmError::Receiver(Arc::new(status))
                    }
                    native_framework::native_activity_thread_runtime::ContextReceiverError::Native(message) => {
                        AlarmError::Delivery(message)
                    }
                })?;
            Ok(())
        };
        register(packages)?;
        let mut other = native_intent::IntentFilter::default();
        for action in [
            "EXTERNAL_APPLICATIONS_UNAVAILABLE",
            "USER_STOPPED",
            "UID_REMOVED",
        ] {
            other.add_action(format!("android.intent.action.{action}"));
        }
        register(other)
    }

    fn on_uninstall_broadcast(
        &self,
        intent: &native_intent::Intent,
        pending: &mut native_framework::native_activity_thread_runtime::BroadcastPendingResult,
    ) -> Result<(), AlarmError> {
        let uid = intent.extra_uid.unwrap_or(-1);
        let _serial = self.lock_serial();
        let action = intent.action.as_deref().ok_or_else(|| {
            AlarmError::IllegalState("NullPointerException: UninstallReceiver action".into())
        })?;
        let packages = match action {
            "android.intent.action.QUERY_PACKAGE_RESTART" => {
                let packages = intent
                    .extra_packages
                    .as_ref()
                    .and_then(|array| array.as_ref())
                    .ok_or_else(|| {
                        AlarmError::IllegalState("NullPointerException: EXTRA_PACKAGES".into())
                    })?;
                for package in packages.iter() {
                    if self.look_for_package(package.as_deref(), uid)? {
                        let mut result = pending.result();
                        result.code = -1; // Activity.RESULT_OK
                        pending.set_result(result).map_err(AlarmError::Delivery)?;
                        break;
                    }
                }
                return Ok(());
            }
            "android.intent.action.USER_STOPPED" => {
                let user = intent.extra_user_handle.unwrap_or(-1);
                if user >= 0 {
                    self.remove_for_user(user)?;
                    // removeUserLocked ignores user 0; the receiver still clears its histories.
                    self.lock_state()?.policy.remove_user_histories(user);
                }
                return Ok(());
            }
            "android.intent.action.UID_REMOVED" => return self.uid_removed(uid),
            "android.intent.action.PACKAGE_ADDED" => {
                self.post_refresh_exact_alarm_candidates()?;
                if intent.extra_replacing.unwrap_or(false) {
                    let uri = intent.data_uri.as_deref().ok_or_else(|| {
                        AlarmError::IllegalState("NullPointerException: PACKAGE_ADDED data".into())
                    })?;
                    let package = native_intent::IntentData::from_uri_for_match(uri)
                        .scheme_specific_part
                        .ok_or_else(|| {
                            AlarmError::IllegalState(
                                "PACKAGE_ADDED URI has no scheme-specific part".into(),
                            )
                        })?;
                    self.post_check_exact_alarm_permission_on_update(uid, package)?;
                }
                return Ok(());
            }
            "android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE" => intent
                .extra_changed_package_list
                .as_ref()
                .and_then(|array| array.clone()),
            "android.intent.action.PACKAGE_REMOVED" | "android.intent.action.PACKAGE_RESTARTED" => {
                if action == "android.intent.action.PACKAGE_REMOVED" {
                    if intent.extra_replacing.unwrap_or(false) {
                        return Ok(());
                    }
                    self.post_refresh_exact_alarm_candidates()?;
                }
                intent
                    .data_uri
                    .as_deref()
                    .and_then(|uri| {
                        native_intent::IntentData::from_uri_for_match(uri).scheme_specific_part
                    })
                    .map(|package| Arc::new(vec![Some(package)]))
            }
            _ => None,
        };
        if let Some(packages) = packages {
            for package in packages.iter() {
                if uid >= 0 {
                    let package = package.as_deref().ok_or_else(|| {
                        AlarmError::IllegalState(
                            "Native UserPackage null-name history path is not implemented".into(),
                        )
                    })?;
                    self.package_removed(package, uid, false)?;
                } else {
                    // Original removeLocked(null) returns, then map/statistics cleanup continues.
                    if let Some(package) = package {
                        self.remove_where_serialized(
                            |alarm| alarm.matches_source_package(package),
                            RemovalReason::Undefined,
                        )?;
                    }
                    self.lock_state()?.priorities.remove(package);
                    self.lock_state()?
                        .broadcast_stats
                        .retain(|(_, name), _| name != package);
                }
            }
        }
        Ok(())
    }

    fn register_state_receiver(
        &self,
        receiver: Box<dyn native_framework::native_activity_thread_runtime::NativeBroadcastReceiver>,
        filter: native_intent::IntentFilter,
    ) -> Result<(), AlarmError> {
        let framework = &self.dependencies.framework;
        framework
            .register_receiver(
                Some(receiver),
                native_framework::native_activity_thread_runtime::ReceiverRegistrationSpec {
                    filter,
                    package_name: "android".to_owned(),
                    feature_id: None,
                    receiver_id: None,
                    required_permission: None,
                    user_id: framework.application_context().user_id() as i32,
                    flags: 0,
                },
            )
            .map(|_| ())
            .map_err(|error| match error {
                native_framework::native_activity_thread_runtime::ContextReceiverError::Original(original) => {
                    AlarmError::Original(original)
                }
                native_framework::native_activity_thread_runtime::ContextReceiverError::Framework(status) => {
                    AlarmError::Receiver(Arc::new(status))
                }
                native_framework::native_activity_thread_runtime::ContextReceiverError::Native(message) => {
                    AlarmError::Delivery(message)
                }
            })
        // No RAII unregister: Context retains the receiver (and its enclosing Alarm instance),
        // including local dispatcher retention when a registration throws.
    }

    fn charging_status_changed(&self, charging: bool) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        self.lock_state()?.app_standby_parole = charging;
        if self.reorder_standby_alarms()? {
            self.reschedule_kernel(self.lock_state()?)?;
            let mut state = self.lock_state()?;
            let changed = recompute_alarm_clocks(&mut state);
            drop(state);
            self.schedule_next_alarm_clock_changed(changed)?;
        }
        Ok(())
    }

    fn reorder_standby_alarms(&self) -> Result<bool, AlarmError> {
        self.reorder_standby_alarms_for(None)
    }

    fn reorder_standby_alarms_for(&self, target: Option<(i32, &str)>) -> Result<bool, AlarmError> {
        let start = native_framework::native_stat_logger::get_time();
        let revision = self.lock_state()?.store.delivery_revision();
        let mut changed = false;
        let mut index = 0;
        loop {
            let next = { self.lock_state()?.store.delivery_at(index, revision)? };
            let Some(mut alarm) = next else { break; };
            index += 1;
            if target.map_or(false, |(user, package)| {
                user_id(alarm.creator_uid) != user
                    || alarm.source_package.as_deref() != Some(package)
            }) {
                continue;
            }
            // One elapsedRealtime per original calculator invocation, before the exemption test.
            let now = elapsed_realtime();
            let exempt = {
                let state = self.lock_state()?;
                state.constants.tare_enabled
                    || crate::native_alarm::policy::is_exempt_from_app_standby(&alarm)
                    || state.app_standby_parole
            };
            let bucket = if exempt {
                None
            } else {
                Some(self.live_standby_bucket(
                    alarm.source_package.as_deref(),
                    user_id(alarm.creator_uid),
                    now,
                )?)
            };
            let mut state = self.lock_state()?;
            let constants = state.constants.clone();
            let State { policy, store, .. } = &mut *state;
            // A reentrant removal may detach the original Alarm from its store. Its calculation
            // still completes; it is not reinserted. A subsequent iterator step detects mutation.
            let alarm = store.delivery_by_id_mut(alarm.id).unwrap_or(&mut alarm);
            changed |= match bucket {
                None => alarm.set_policy_elapsed(crate::native_alarm::model::POLICY_APP_STANDBY, now),
                Some(bucket) => policy.apply_standby_bucket(alarm, bucket, &constants, now),
            };
        }
        self.lock_state()?.store.finish_delivery_updates(changed);
        self.stat_logger.log_duration_stat(0, start).map_err(AlarmError::Original)?;
        Ok(changed)
    }

    pub(crate) fn time_tick_received(
        &self,
        completion: binder::Strong<dyn native_alarm_listener_aidl::aidl::android::app::IAlarmCompleteListener::IAlarmCompleteListener>,
    ) -> Result<(), AlarmError> {
        let listener = self
            .lock_state()?
            .time_tick
            .as_ref()
            .ok_or_else(|| AlarmError::IllegalState("TIME_TICK before onStart".to_owned()))?
            .trigger
            .as_binder();
        self.alarm_handler().post_time_tick(
            self.self_ref.upgrade().expect("Alarm owner is alive"),
            Some((listener, completion)),
        )?;
        {
            let _serial = self.lock_serial();
            let now = current_time_millis();
            self.lock_state()?.last_tick_received = now;
        }
        self.schedule_time_tick()
    }

    pub(crate) fn send_time_tick_broadcast(&self) -> Result<(), AlarmError> {
        use native_framework::native_activity_thread_runtime::{BroadcastResult, SendBroadcastRequest};
        let (intent, options) = {
            let state = self.lock_state()?;
            let tick = state
                .time_tick
                .as_ref()
                .ok_or_else(|| AlarmError::IllegalState("TIME_TICK before onStart".to_owned()))?;
            (tick.intent.clone(), tick.options.clone())
        };
        self.dependencies
            .framework
            .send_broadcast(SendBroadcastRequest {
                calling_package: "android".to_owned(),
                calling_feature_id: None,
                intent,
                owner_payload: Vec::new(),
                resolved_type: None,
                required_permissions: Vec::new(),
                excluded_permissions: Vec::new(),
                excluded_packages: Vec::new(),
                app_op: None,
                options,
                result_to: None,
                initial_result: BroadcastResult::default(),
                ordered: false,
                sticky: false,
                user_id: -1,
                broadcast_allow_list: None,
                timeout_exempt: false,
                share_identity: false,
            })
            .map(|_| ())
            .map_err(AlarmError::Broadcast)
    }

    fn send_time_broadcast(
        &self,
        action: &str,
        zone_id: Option<String>,
        reason: i32,
    ) -> Result<(), AlarmError> {
        use native_framework::native_activity_thread_runtime::{BroadcastResult, SendBroadcastRequest};
        let mut intent = native_intent::Intent::with_action(action);
        intent.flags = 0x2000_0000 | 0x0100_0000 | 0x0400_0000 | 0x0020_0000;
        intent.time_zone = zone_id;
        let duration = self
            .activity_manager_internal()?
            .boot_time_temp_allowlist_duration();
        self.options
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .time
            .set_temporary_app_allowlist(duration, 0, reason, Some(""));
        // Do not create an Alarm-local options projection or make setter+toBundle a new
        // transaction. Both producers use this same mutable original object.
        let options = self
            .options
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .time
            .snapshot()
            .map_err(|error| AlarmError::IllegalState(error.to_string()))?;
        self.dependencies
            .framework
            .send_broadcast(SendBroadcastRequest {
                calling_package: "android".to_owned(),
                calling_feature_id: None,
                intent,
                owner_payload: Vec::new(),
                resolved_type: None,
                required_permissions: Vec::new(),
                excluded_permissions: Vec::new(),
                excluded_packages: Vec::new(),
                app_op: None,
                options: options.into(),
                result_to: None,
                initial_result: BroadcastResult::default(),
                ordered: false,
                sticky: false,
                user_id: -1,
                broadcast_allow_list: None,
                timeout_exempt: false,
                share_identity: false,
            })
            .map(|_| ())
            .map_err(AlarmError::Broadcast)
    }

    /// Original ClockReceiver.scheduleTimeTickEvent, not an external scheduling effect.
    pub fn schedule_time_tick(&self) -> Result<(), AlarmError> {
        let now = current_time_millis();
        let next = 60_000i64.wrapping_mul((now / 60_000).wrapping_add(1));
        let delay = next.wrapping_sub(now);
        let (listener, allow_while_idle) = {
            let state = self.lock_state()?;
            (
                state
                    .time_tick
                    .as_ref()
                    .map(|tick| tick.trigger.as_binder()),
                state.constants.time_tick_allowed_while_idle,
            )
        };
        let when = elapsed_realtime().wrapping_add(delay);
        if let Some(listener) = listener {
            self.set_validated(
                CallerIdentity {
                    uid: unsafe { libc::getuid() } as i32,
                    pid: unsafe { libc::getpid() },
                    package_name: "android".to_owned(),
                },
                SetAlarmRequest {
                    alarm_type: AlarmType::ElapsedRealtime as i32,
                    trigger_at_time_millis: when,
                    window_length_millis: 0,
                    interval_millis: 0,
                    flags: FLAG_STANDALONE
                        | if allow_while_idle {
                            FLAG_ALLOW_WHILE_IDLE_UNRESTRICTED
                        } else {
                            0
                        },
                    operation: None,
                    direct_listener: Some(listener),
                    listener_tag: Some("TIME_TICK".to_owned()),
                    work_source: None,
                    alarm_clock: None,
                },
                ExactAllowReason::PowerAllowlist,
                None,
            )?;
        } else {
            native_log_output::warning(
                native_log_output::SYSTEM,
                "AlarmManager",
                "Alarms must either supply a PendingIntent or an AlarmReceiver",
            );
        }
        let _serial = self.lock_serial();
        self.lock_state()?.last_tick_set = now;
        Ok(())
    }

    /// Original ClockReceiver.scheduleDateChangedEvent calculation and direct same-owner setImpl.
    pub fn schedule_date_changed(&self) -> Result<(), AlarmError> {
        let mut calendar = native_calendar::get_instance_owned()
            .map_err(|cause| AlarmError::Calendar(AlarmCalendarFailure(Arc::new(cause))))?;
        let now = current_time_millis();
        calendar.set_time_in_millis(now);
        calendar.set_clock_fields([0, 0, 0, 0]);
        calendar.add_days(1);
        let rtc_millis = calendar.time_in_millis();
        let operation = self.lock_state()?.date_change_sender.clone();
        let Some(operation) = operation else {
            // Original getBroadcastAsUser can return null; setImpl(null,null) logs and returns.
            // Calendar computation still precedes that call. No synthesized sender or fallback.
            native_log_output::warning(native_log_output::SYSTEM, "AlarmManager",
                "Alarms must either supply a PendingIntent or an AlarmReceiver");
            return Ok(());
        };
        self.set_validated(
            CallerIdentity {
                uid: unsafe { libc::getuid() } as i32,
                pid: unsafe { libc::getpid() },
                package_name: "android".to_owned(),
            },
            SetAlarmRequest {
                alarm_type: AlarmType::Rtc as i32,
                trigger_at_time_millis: rtc_millis,
                window_length_millis: 0,
                interval_millis: 0,
                flags: FLAG_STANDALONE,
                operation: Some(operation),
                direct_listener: None,
                listener_tag: None,
                work_source: None,
                alarm_clock: None,
            },
            ExactAllowReason::PowerAllowlist,
            None,
        )
    }

    /// ClockReceiver.onReceive; Android 14's KERNEL_TIME_ZONE_SYNC_ENABLED is false.
    pub fn on_clock_broadcast(&self, action: &str) -> Result<(), AlarmError> {
        if action == "android.intent.action.DATE_CHANGED" {
            self.schedule_date_changed()?;
        }
        Ok(())
    }

    fn process_kernel_event(
        &self,
        mut mask: i32,
        counters: &crate::native_alarm::alarm_thread::Counters,
    ) -> Result<(), AlarmError> {
        let clocks = ClockSnapshot::read();
        {
            let _serial = self.lock_serial();
            self.lock_state()?.last_wakeup = clocks.elapsed_realtime_millis;
        }
        if mask == 0 {
            native_log_wtf::wtf(
                native_log_wtf::SYSTEM,
                "AlarmManager",
                &format!(
                    "waitForAlarm returned 0, nowRTC = {}, nowElapsed = {}",
                    clocks.current_time_millis, clocks.elapsed_realtime_millis
                ),
                None,
            );
        }
        if mask & TIME_CHANGED_MASK != 0 {
            let changed = {
                let _serial = self.lock_serial();
                let state = self.lock_state()?;
                let last = state.last_time_change_clock_time;
                let expected = last.wrapping_add(
                    clocks
                        .elapsed_realtime_millis
                        .wrapping_sub(state.last_time_change_realtime),
                );
                // Original strict comparisons: exactly +/-1000 ms is still filtered.
                last == 0
                    || clocks.current_time_millis < expected.wrapping_sub(1000)
                    || clocks.current_time_millis > expected.wrapping_add(1000)
            };
            if changed {
                crate::native_alarm::stats::wall_clock_time_shifted(clocks.current_time_millis);
                // Separate original removeImpl calls, outside a whole-event mLock. Removal
                // callbacks can reenter Alarm; do not retain a State borrow across them.
                let tick = self
                    .lock_state()?
                    .time_tick
                    .as_ref()
                    .map(|tick| tick.trigger.as_binder());
                if let Some(listener) = tick {
                    self.remove_with_reason(
                        &DeliveryIdentity::Listener(listener),
                        RemovalReason::Undefined,
                    )?;
                }
                let date = self.lock_state()?.date_change_sender.clone();
                if let Some(operation) = date {
                    self.remove_with_reason(
                        &DeliveryIdentity::PendingIntent(operation.as_binder()),
                        RemovalReason::Undefined,
                    )?;
                }
                self.reevaluate_rtc()?;
                self.schedule_time_tick()?;
                self.schedule_date_changed()?;
                {
                    let _serial = self.lock_serial();
                    let mut state = self.lock_state()?;
                    state.num_time_changed = state.num_time_changed.wrapping_add(1);
                    state.last_time_change_clock_time = clocks.current_time_millis;
                    state.last_time_change_realtime = clocks.elapsed_realtime_millis;
                }
                self.send_time_broadcast("android.intent.action.TIME_SET", None, 205)?;
                // A real shift must process overdue alarms in THIS iteration, even when the
                // kernel reported TIME_CHANGED alone. A filtered pure change does nothing.
                mask |= IS_WAKEUP_MASK;
            }
        }
        if mask != TIME_CHANGED_MASK {
            let _serial = self.lock_serial();
            self.lock_state()?.last_trigger = clocks.elapsed_realtime_millis;
            self.trigger_and_deliver(clocks.elapsed_realtime_millis, counters)?;
        } else {
            let _serial = self.lock_serial();
            self.reschedule_kernel(self.lock_state()?)?;
        }
        Ok(())
    }

    fn reevaluate_rtc(&self) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        let mut state = self.lock_state()?;
        // Actual clock reads are the original gettimeofday/libutils operations, not injected
        // owner callbacks. Apply each RTC conversion in place, in store order, and sort once.
        // No temporary Alarm clone vector or per-alarm shadow map is needed.
        let changed = state.store.update_deliveries(|alarm| {
            alarm.alarm_type.is_rtc()
                && alarm.set_policy_elapsed(
                    POLICY_REQUESTER,
                    convert_to_elapsed(alarm.original_when_millis, alarm.alarm_type),
                )
        });
        if changed && state.pending_idle_until.is_some() {
            let next_is_rtc = state
                .next_wake_from_idle
                .and_then(|id| {
                    state
                        .store
                        .as_list()
                        .into_iter()
                        .find(|alarm| alarm.id == id)
                })
                .map_or(false, |alarm| alarm.alarm_type.is_rtc());
            if next_is_rtc && adjust_idle_until_for_next_wake(&mut state) {
                let idle_id = state.pending_idle_until;
                let idle_time = idle_id
                    .and_then(|id| {
                        state
                            .store
                            .as_list()
                            .into_iter()
                            .find(|alarm| alarm.id == id)
                    })
                    .map(|alarm| alarm.when_elapsed);
                let constants = state.constants.clone();
                let State { store, policy, .. } = &mut *state;
                store.update_deliveries(|alarm| {
                    let previous = (alarm.when_elapsed, alarm.max_when_elapsed);
                    policy.apply_device_idle(
                        alarm,
                        &constants,
                        elapsed_realtime(),
                        if Some(alarm.id) == idle_id {
                            None
                        } else {
                            idle_time
                        },
                    );
                    previous != (alarm.when_elapsed, alarm.max_when_elapsed)
                });
            }
        }
        // Only requested times changed: do not select a different next-wake identity or publish
        // next-alarm-clock changes, and do not re-arm the kernel for an unchanged delivery set.
        if changed {
            self.reschedule_kernel(state)?;
        }
        Ok(())
    }

    // Original AlarmManagerService.isBackgroundRestricted. In particular, isActivity is a
    // real PendingIntent query before the core-UID check, not the cached scheduling-time kind.
    fn is_background_restricted(&self, alarm: &Alarm) -> Result<bool, AlarmError> {
        if alarm.alarm_clock.is_some() {
            return Ok(false);
        }
        if let DeliveryTarget::PendingIntent(target) = &alarm.target {
            if target
                .operation
                .info()
                .map_err(AlarmError::PendingIntent)?
                .kind
                == PendingIntentKind::Activity
            {
                return Ok(false);
            }
        }
        if is_core_uid(alarm.creator_uid) {
            return Ok(false);
        }
        self.tracker_background_restricted(alarm)
    }

    // Shared original triggerAlarmsLocked work; both the driver and Handler branches use it.
    fn trigger_alarms_serialized(&self, now_elapsed: i64) -> Result<Vec<Alarm>, AlarmError> {
        let mut due = {
            let mut state = self.lock_state()?;
            state.store.remove_pending(now_elapsed)
        };
        let mut deliver = Vec::new();
        for alarm in due.drain(..) {
            if self.is_background_restricted(&alarm)? {
                // Commit each original append before the next external query. A subsequent
                // query failure must not discard an already deferred alarm. The source comment
                // about WAKE_FROM_IDLE/IDLE_UNTIL is not an extra flag-based exemption.
                self.lock_state()?
                    .pending_background
                    .entry(alarm.creator_uid)
                    .or_default()
                    .push(alarm);
            } else {
                deliver.push(alarm);
            }
        }

        {
            let mut state = self.lock_state()?;
            for alarm in &mut deliver {
                alarm.count = 1;
                if alarm.repeat_interval_millis > 0 {
                    alarm.count = alarm.count.saturating_add(
                        (now_elapsed.saturating_sub(alarm.requested_elapsed())
                            / alarm.repeat_interval_millis) as i32,
                    );
                }
                if state.pending_idle_until == Some(alarm.id) {
                    state.pending_idle_until = None;
                }
                if state.next_wake_from_idle == Some(alarm.id) {
                    state.next_wake_from_idle = None;
                }
            }
            refresh_idle_markers(&mut state);
            adjust_idle_until_for_next_wake(&mut state);
        }

        // Recurrences are installed before dispatch and preserve PendingIntent identity. Direct
        // listeners cannot repeat by Binder validation.
        let repeating: Vec<_> = deliver
            .iter()
            .filter(|alarm| alarm.repeat_interval_millis > 0)
            .cloned()
            .collect();
        for alarm in repeating {
            self.reschedule_repeating(&alarm, now_elapsed)?;
        }

        self.calculate_delivery_priorities(&mut deliver, true)?;
        sort_for_dispatch(&mut deliver);
        Ok(deliver)
    }

    fn process_handler_alarm_event(&self) -> Result<(), AlarmError> {
        let alarms = {
            let _serial = self.lock_serial();
            let now_elapsed = elapsed_realtime();
            let alarms = self.trigger_alarms_serialized(now_elapsed)?;
            let mut state = self.lock_state()?;
            let changed = recompute_alarm_clocks(&mut state);
            drop(state);
            self.schedule_next_alarm_clock_changed(changed)?;
            alarms
        };
        // The original no-driver branch sends outside mLock, with no fill-in Intent, finished
        // receiver or Handler. It does not use DeliveryTracker, wakelock or normal batch effects.
        for alarm in alarms {
            let options = self.alarm_operation_options(&alarm)?;
            let operation = match &alarm.target {
                DeliveryTarget::PendingIntent(target) => &target.operation,
                _ => {
                    return Err(AlarmError::IllegalState(
                        "listener has no PendingIntent".to_owned(),
                    ))
                }
            };
            let request = native_framework::native_pending_intent_client::PendingIntentSendRequest {
                code: 0,
                fill_in: None,
                required_permission: None,
                options,
                ..Default::default()
            };
            match operation.send_alarm(
                &self.dependencies.framework.application_thread(),
                request,
                None,
            ) {
                Ok(()) => {}
                Err(error) if error.is_canceled() => {
                    if alarm.repeat_interval_millis > 0 {
                        self.remove_with_reason(
                            &alarm.target.capability(),
                            RemovalReason::Undefined,
                        )?;
                    }
                }
                Err(error) => return Err(AlarmError::PendingIntent(error)),
            }
            self.lock_state()?.decrement_count(alarm.uid);
        }
        Ok(())
    }

    fn trigger_and_deliver(
        &self,
        now_elapsed: i64,
        counters: &crate::native_alarm::alarm_thread::Counters,
    ) -> Result<(), AlarmError> {
        let mut deliver = self.trigger_alarms_serialized(now_elapsed)?;
        let wakeups = deliver.iter().filter(|alarm| alarm.wakeup).count() as i32;
        let has_wakeup = wakeups != 0;
        let mut pending = {
            let mut state = self.lock_state()?;
            let can_delay = check_allow_nonwakeup_delay(&state, now_elapsed);
            if !has_wakeup && can_delay {
                state.defer_nonwakeup(&mut deliver, now_elapsed);
                self.reschedule_kernel(state)?;
                let mut state = self.lock_state()?;
                let changed = recompute_alarm_clocks(&mut state);
                drop(state);
                return self.schedule_next_alarm_clock_changed(changed);
            }
            if !state.pending_nonwakeup.is_empty() {
                state.record_nonwakeup_delay(now_elapsed);
            }
            std::mem::take(&mut state.pending_nonwakeup)
        };
        if !pending.is_empty() {
            self.calculate_delivery_priorities(&mut pending, false)?;
            deliver.append(&mut pending);
            sort_for_dispatch(&mut deliver);
        }
        let false_wakeup =
            self.lock_state()?.last_time_change_realtime != now_elapsed && deliver.is_empty();
        if false_wakeup {
            counters.false_wakeup(now_elapsed);
        }
        let metrics = crate::native_alarm::metrics::Batch::capture(&deliver, wakeups);
        let wakeup_uids: Vec<_> = deliver
            .iter()
            .filter(|alarm| alarm.wakeup)
            .map(|alarm| alarm.uid)
            .collect();
        if !wakeup_uids.is_empty() {
            if let Some(battery_stats) = self.battery_stats_internal.get().and_then(Option::as_ref)
            {
                battery_stats
                    .note_waking_alarm_batch(now_elapsed, &wakeup_uids)
                    .map_err(|error| AlarmError::Delivery(error.to_string()))?;
            }
        }
        self.deliver_alarms(deliver, now_elapsed)?;
        self.reorder_all_policies(now_elapsed)?;
        let mut state = self.lock_state()?;
        let changed = recompute_alarm_clocks(&mut state);
        self.reschedule_kernel(state)?;
        self.schedule_next_alarm_clock_changed(changed)?;
        metrics.push();
        Ok(())
    }

    fn reschedule_repeating(&self, alarm: &Alarm, now_elapsed: i64) -> Result<(), AlarmError> {
        let delta = i64::from(alarm.count).saturating_mul(alarm.repeat_interval_millis);
        let next_elapsed = alarm.requested_elapsed().saturating_add(delta);
        let next_max = max_trigger_time(now_elapsed, next_elapsed, alarm.repeat_interval_millis);
        let next_id = {
            let mut state = self.lock_state()?;
            state.allocate_alarm_id()?
        };
        let next = Alarm::new(
            next_id,
            alarm.alarm_type,
            alarm.original_when_millis.saturating_add(delta),
            next_elapsed,
            next_max.saturating_sub(next_elapsed),
            alarm.repeat_interval_millis,
            alarm.target.clone(),
            None,
            alarm.work_source.clone(),
            alarm.flags,
            alarm.alarm_clock.clone(),
            alarm.uid,
            alarm.package_name.clone(),
            None,
            ExactAllowReason::NotApplicable,
        )?;
        self.set_impl_locked(next, now_elapsed)
    }

    // Original deliverAlarmsLocked boundary: one failed alarm does not stop the batch.
    fn deliver_alarms(&self, alarms: Vec<Alarm>, now: i64) -> Result<(), AlarmError> {
        self.lock_state()?.last_alarm_delivery = now;
        for alarm in alarms {
            let result = (|| {
                self.note_alarm_history(&alarm, true)?;
                self.deliver_one(&alarm, now)?;
                if self.boot_state().tare_mode != 0 {
                    return Err(AlarmError::IllegalState(
                        "Alarm TARE non-OFF event reporting path is unfinished".to_owned()));
                }
                if self.lock_state()?.constants.tare_enabled && alarm.repeat_interval_millis <= 0 {
                    return Err(AlarmError::IllegalState(
                        "Alarm TARE ON bill/listener/cache unregister path is unfinished".to_owned()));
                }
                Ok::<(), AlarmError>(())
            })();
            if let Err(error) = result {
                native_log_output::warning(
                    native_log_output::SYSTEM,
                    "AlarmManager",
                    &format!("Failure sending alarm. {error:?}"),
                );
            }
            self.lock_state()?.decrement_count(alarm.uid);
        }
        Ok(())
    }

    // The original toBundle snapshot belongs to this alarm; later Constants updates must
    // not change previously scheduled alarms. The shared options owner defines serialization.
    fn idle_options_snapshot(
        &self,
        selection: IdleOptions,
    ) -> Result<native_framework::native_pending_intent_client::PendingIntentOptions, AlarmError> {
        self.options
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .idle_snapshot(selection)
    }

    fn alarm_operation_options(
        &self,
        alarm: &Alarm,
    ) -> Result<native_framework::native_pending_intent_client::PendingIntentOptions, AlarmError> {
        if let Some(options) = &alarm.idle_options {
            return Ok(options.clone());
        }
        let operation = match &alarm.target {
            DeliveryTarget::PendingIntent(target) => &target.operation,
            _ => {
                return Err(AlarmError::IllegalState(
                    "listener has no PendingIntent".to_owned(),
                ))
            }
        };
        let is_activity = operation.info().map_err(AlarmError::PendingIntent)?.kind
            == native_framework::native_pending_intent_client::PendingIntentKind::Activity;
        // getAlarmOperationBundle chooses ActivityOptions only for an activity sender;
        // all other kinds use the basic alarm BroadcastOptions, without a temporary grant.
        self.options
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .operation_snapshot(is_activity)
    }

    fn send_pending_intent(
        &self,
        alarm: &Alarm,
        request: native_framework::native_pending_intent_client::PendingIntentSendRequest,
    ) -> Result<DispatchOutcome, AlarmError> {
        let operation = match &alarm.target {
            DeliveryTarget::PendingIntent(target) => &target.operation,
            _ => {
                return Err(AlarmError::IllegalState(
                    "listener has no PendingIntent".to_owned(),
                ))
            }
        };
        let owner = self
            .self_ref
            .upgrade()
            .expect("Alarm service is alive during delivery");
        let completed_operation = operation.clone();
        let finished = native_framework::native_pending_intent_client::PendingIntentAlarmFinished {
            handler: self.alarm_handler().handler().clone(),
            callback: Arc::new(move || {
                owner
                    .complete_pending_intent(&completed_operation)
                    .map_err(native_handler_runtime::CallbackFailure::new)
            }),
        };
        // The shared client retains the actual PendingIntent object in FinishedDispatcher.
        // Its post returns to the original AlarmHandler, then reenters this owner's monitor.
        match operation.send_alarm(
            &self.dependencies.framework.application_thread(),
            request,
            Some(finished),
        ) {
            Ok(()) => Ok(DispatchOutcome::Accepted),
            Err(error) if error.is_canceled() => Ok(DispatchOutcome::PendingIntentCanceled),
            Err(error) => Err(AlarmError::PendingIntent(error)),
        }
    }

    fn deliver_one(&self, alarm: &Alarm, now: i64) -> Result<(), AlarmError> {
        {
            let attribution_uid = alarm
                .work_source
                .as_ref()
                .filter(|source| !source.is_empty())
                .map_or(alarm.creator_uid, |source| source.attribution_uid());
            let _work_source = native_binder_process::BinderCallingWorkSource::set(attribution_uid);
            match &alarm.target {
                DeliveryTarget::PendingIntent(_) => {
                    {
                        let mut state = self.lock_state()?;
                        state.send_count = state.send_count.wrapping_add(1);
                    }
                    let options = self.alarm_operation_options(alarm)?;
                    let fill_in = {
                        let mut state = self.lock_state()?;
                        state.background_intent.alarm_count = Some(alarm.count);
                        native_framework::native_pending_intent_client::PendingIntentItem {
                            intent: state.background_intent.clone(),
                            owner_payload: Vec::new(),
                            // The original mBackgroundIntent has neither data nor MIME type.
                            resolved_type: None,
                        }
                    };
                    let request = native_framework::native_pending_intent_client::PendingIntentSendRequest {
                        code: 0,
                        fill_in: Some(fill_in),
                        required_permission: None,
                        options,
                        ..Default::default()
                    };
                    match self.send_pending_intent(alarm, request)? {
                        DispatchOutcome::Accepted => {}
                        DispatchOutcome::PendingIntentCanceled => {
                            if alarm.repeat_interval_millis > 0 {
                                self.remove_with_reason(
                                    &alarm.target.capability(),
                                    RemovalReason::Undefined,
                                )?;
                            }
                            {
                                let mut state = self.lock_state()?;
                                state.send_finish_count = state.send_finish_count.wrapping_add(1);
                            }
                            return Ok(());
                        }
                        DispatchOutcome::ListenerUnreachable => {
                            return Err(AlarmError::IllegalState(
                                "PendingIntent adapter returned listener outcome".to_owned(),
                            ));
                        }
                    }
                }
                DeliveryTarget::DirectListener { listener } => {
                    {
                        let mut state = self.lock_state()?;
                        state.listener_count = state.listener_count.wrapping_add(1);
                    }
                    self.listener_death_recipient()
                        .unlink(listener)
                        .map_err(|error| AlarmError::Delivery(error.to_string()))?;
                    // Original catch surrounds doAlarm and timeout enqueue, not unlinkToDeath.
                    let dispatched = (|| {
                        let target: binder::Strong<dyn native_alarm_listener_aidl::aidl::android::app::IAlarmListener::IAlarmListener> =
                            binder::FromIBinder::try_from(listener.clone())
                                .map_err(|error| AlarmError::Delivery(format!("{error:?}")))?;
                        target
                            .r#doAlarm(&self.completion)
                            .map_err(|error| AlarmError::Delivery(format!("{error:?}")))?;
                        let timeout = self.lock_state()?.constants.listener_timeout_millis;
                        self.post_alarm_message(
                            crate::native_alarm::handler::AlarmMessage::ListenerTimeout(listener.clone()),
                            timeout,
                        )
                    })();
                    if dispatched.is_err() {
                        {
                            let mut state = self.lock_state()?;
                            state.listener_finish_count =
                                state.listener_finish_count.wrapping_add(1);
                        }
                        return Ok(());
                    }
                }
            }
        } // Restore ThreadLocalWorkSource before wakelock and delivery tracking.

        let first = self.lock_state()?.broadcast_ref_count == 0;
        if first {
            self.set_wakelock_work_source(alarm, true)?;
            self.alarm_wake_lock()?
                .acquire()
                .map_err(|error| AlarmError::Power(Arc::new(error)))?;
            self.post_alarm_message(crate::native_alarm::handler::AlarmMessage::ReportAlarmsActive(true), 0)?;
        }
        let (stats_uid, stats_package) = match &alarm.target {
            DeliveryTarget::PendingIntent(target) => {
                let info = target.operation.info().map_err(AlarmError::PendingIntent)?;
                (
                    info.creator_uid.map_or(-1, |uid| uid as i32),
                    info.creator_package,
                )
            }
            DeliveryTarget::DirectListener { .. } => (alarm.uid, Some(alarm.package_name.clone())),
        };
        let stats;
        {
            let mut state = self.lock_state()?;
            stats = crate::native_alarm::stats::for_delivery(
                &mut state.broadcast_stats,
                stats_uid,
                stats_package,
                alarm.stats_tag.clone(),
                now,
            );
            state.in_flight.push(InFlight {
                alarm: alarm.clone(),
                stats: stats.clone(),
            });
            state.broadcast_ref_count = state.broadcast_ref_count.wrapping_add(1);
        }
        if alarm.operation_kind == Some(PendingIntentKind::Broadcast) {
            let listeners = self.lock_state()?.in_flight_listeners.clone();
            for listener in listeners {
                listener.broadcast_alarm_pending(alarm.uid)?;
            }
        }
        let doze = self.lock_state()?.pending_idle_until.is_some();
        let battery_saver = self.tracker_force_all_enabled();
        let doze_or_battery = doze || battery_saver;
        self.lock_state()?
            .policy
            .record_delivery(alarm, now, doze_or_battery);
        stats.begin(now, alarm.wakeup);
        if alarm.wakeup {
            self.operational()?.activity.note_wakeup_alarm(alarm)?;
        }
        // Do not synthesize completion when a later effect fails: the accepted delivery retains
        // its original completion callback/timeout and wakelock accounting.
        Ok(())
    }

    /// Original onSendFinished counts every callback, even when no in-flight object matches.
    /// The adapter passes Framework PendingIntent object identity, not IIntentSender equality.
    pub fn complete_pending_intent(
        &self,
        operation: &native_framework::native_pending_intent_client::NativePendingIntent,
    ) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        {
            let mut state = self.lock_state()?;
            state.send_finish_count = state.send_finish_count.wrapping_add(1);
        }
        let completed = self.remove_in_flight(|flight| {
            matches!(&flight.alarm.target,
            DeliveryTarget::PendingIntent(target) if target.operation.same_instance(operation))
        })?;
        if completed.is_none() {
            self.log.warning(&format!(
                "No in-flight alarm for PendingIntent {operation:?}"
            )).map_err(AlarmError::Original)?;
        }
        self.update_tracking(completed)
    }

    /// Completes a listener; a late completion after timeout does not decrement tracking again.
    pub fn complete_listener(
        &self,
        listener: Option<&binder::SpIBinder>,
    ) -> Result<(), AlarmError> {
        let Some(listener) = listener else {
            self.log.warning(&format!("Invalid alarmComplete: uid={} pid={}",
                binder::ThreadState::get_calling_uid(), binder::ThreadState::get_calling_pid())).map_err(AlarmError::Original)?;
            return Ok(());
        };
        let _identity = native_binder_process::BinderCallingIdentity::clear();
        let _serial = self.lock_serial();
        self.alarm_handler().cancel_listener_timeout(listener)?;
        self.finish_listener(listener, false)
    }

    /// Handles a direct-listener timeout with the original spurious-timeout warning.
    pub fn listener_timed_out(&self, listener: &binder::SpIBinder) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        self.finish_listener(listener, true)
    }

    fn finish_listener(
        &self,
        listener: &binder::SpIBinder,
        timed_out: bool,
    ) -> Result<(), AlarmError> {
        let completed = self.remove_in_flight(|flight| {
            matches!(&flight.alarm.target,
            DeliveryTarget::DirectListener { listener: target } if target == listener)
        })?;
        if let Some(completed) = completed {
            self.update_tracking(Some(completed))?;
            let mut state = self.lock_state()?;
            state.listener_finish_count = state.listener_finish_count.wrapping_add(1);
        } else {
            self.log
                .warning(&format!("No in-flight alarm for listener {listener:?}" )).map_err(AlarmError::Original)?;
            if timed_out {
                self.log
                    .warning(&format!("Spurious timeout of listener {listener:?}" )).map_err(AlarmError::Original)?;
            }
        }
        Ok(())
    }

    fn remove_in_flight(
        &self,
        predicate: impl Fn(&InFlight) -> bool,
    ) -> Result<Option<InFlight>, AlarmError> {
        let state = self.lock_state()?;
        let Some(index) = state.in_flight.iter().position(predicate) else { return Ok(None); };
        let completed = state.in_flight[index].alarm.clone();
        drop(state);
        if completed.operation_kind == Some(PendingIntentKind::Broadcast) {
            let listeners = self.lock_state()?.in_flight_listeners.clone();
            for listener in listeners {
                listener.broadcast_alarm_complete(completed.uid)?;
            }
        }
        Ok(Some(self.lock_state()?.in_flight.remove(index)))
    }

    fn update_tracking(&self, completed: Option<InFlight>) -> Result<(), AlarmError> {
        if let Some(completed) = completed {
            let now = elapsed_realtime();
            completed.stats.finish(now);
            self.note_alarm_history(&completed.alarm, false)?;
        }
        let released = {
            let mut state = self.lock_state()?;
            state.broadcast_ref_count = state.broadcast_ref_count.wrapping_sub(1);
            state.broadcast_ref_count == 0
        };
        if released {
            self.post_alarm_message(crate::native_alarm::handler::AlarmMessage::ReportAlarmsActive(false), 0)?;
            self.alarm_wake_lock()?
                .release()
                .map_err(|error| AlarmError::Power(Arc::new(error)))?;
            let remaining: Vec<_> = self
                .lock_state()?
                .in_flight
                .iter()
                .map(|flight| flight.alarm.clone())
                .collect();
            if !remaining.is_empty() {
                self.log.warning(&format!(
                    "Finished all dispatches with {} remaining inflights",
                    remaining.len()
                )).map_err(AlarmError::Original)?;
                for (index, alarm) in remaining.iter().enumerate() {
                    self.log
                        .warning(&format!("  Remaining #{index}: {alarm:?}" )).map_err(AlarmError::Original)?;
                }
                self.lock_state()?.in_flight.clear();
            }
        } else {
            let next = self
                .lock_state()?
                .in_flight
                .first()
                .map(|flight| flight.alarm.clone());
            if let Some(next) = next {
                self.set_wakelock_work_source(&next, false)?;
            } else {
                self.log
                    .warning("Alarm wakelock still held but sent queue empty").map_err(AlarmError::Original)?;
                self.alarm_wake_lock()?
                    .set_work_source(None)
                    .map_err(|error| AlarmError::Power(Arc::new(error)))?;
            }
        }
        Ok(())
    }

    /// Removes scheduled alarms after a direct listener Binder dies.
    pub fn listener_died(&self, listener: &binder::SpIBinder) -> Result<(), AlarmError> {
        self.remove_with_reason(
            &DeliveryIdentity::Listener(listener.clone()),
            RemovalReason::ListenerBinderDied,
        )
    }

    /// Original AlarmManagerInternal.remove posts message 7 on the same Alarm Handler.
    pub(crate) fn remove_pending_intent(
        &self,
        operation: Option<&native_framework::native_pending_intent_client::NativePendingIntent>,
    ) -> Result<(), AlarmError> {
        self.post_alarm_message(
            crate::native_alarm::handler::AlarmMessage::RemoveCanceled(operation.cloned()),
            0,
        )
    }

    /// Schedules or cancels exact-listener cleanup after a UID cached-state change.
    pub fn uid_cached_changed(&self, uid: i32, cached: bool) -> Result<(), AlarmError> {
        let delay = self
            .lock_state()?
            .constants
            .cached_listener_removal_delay_millis;
        if cached && !self.alarm_handler().has_cached_removal(uid) {
            self.post_alarm_message(
                crate::native_alarm::handler::AlarmMessage::RemoveCachedListeners(uid),
                delay,
            )
        } else {
            self.alarm_handler().cancel_cached_removal(uid)
        }
    }

    /// Executes delayed removal of exact direct listeners owned by a cached UID.
    pub fn remove_exact_listeners_for_cached_uid(&self, uid: i32) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        self.remove_where_serialized(
            |alarm| {
                if alarm.uid != uid || !alarm.is_exact() || !alarm.target.is_listener() {
                    return false;
                }
                native_log_wtf::wtf(
                    native_log_wtf::SYSTEM,
                    "AlarmManager",
                    &format!(
                        "Alarm {} being removed for {}:{} because the app went into cached state",
                        alarm.listener_tag.as_deref().unwrap_or("null"),
                        native_framework::native_user_handle::format_uid(alarm.uid),
                        alarm.package_name
                    ),
                    None,
                );
                true
            },
            RemovalReason::ListenerCached,
        )
    }

    /// Removes affected exact alarms and optionally kills the UID after access revocation.
    pub fn exact_alarm_permission_revoked(
        &self,
        uid: i32,
        package: Option<&str>,
        kill_uid: bool,
    ) -> Result<(), AlarmError> {
        if self.exact_permission_exempt(uid)?
            || !self
                .dependencies
                .permissions
                .exact_alarm_change_enabled(package, user_id(uid))?
        {
            return Ok(());
        }
        native_log_output::warning_record(
            native_log_output::SYSTEM,
            "AlarmManager",
            &format!(
                "Package {}, uid {uid} lost permission to set exact alarms!",
                package.unwrap_or("null")
            ),
        );
        {
            let _serial = self.lock_serial();
            self.remove_where_serialized(
                |alarm| {
                    alarm.uid == uid
                        && Some(alarm.package_name.as_str()) == package
                        && alarm.is_exact()
                },
                RemovalReason::ExactPermissionRevoked,
            )?;
        }
        if kill_uid
            && self
                .lock_state()?
                .constants
                .kill_on_schedule_exact_alarm_revoked
        {
            self.dependencies.permissions.kill_uid(
                app_id(uid),
                user_id(uid),
                "schedule_exact_alarm revoked",
            )?;
        }
        Ok(())
    }

    /// Original sendScheduleExactAlarmPermissionStateChangedBroadcast. This is an Alarm owner
    /// effect, not a Handler effect: the AppOps callback calls it after computing the new mode.
    /// A fresh BroadcastOptions object is created for each rare grant notification.
    pub fn exact_alarm_permission_granted(
        &self,
        package: Option<&str>,
        user: i32,
    ) -> Result<(), AlarmError> {
        use native_framework::native_activity_thread_runtime::{BroadcastResult, SendBroadcastRequest};
        let mut intent = native_intent::Intent::with_action(
            "android.app.action.SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED",
        );
        intent.flags = 0x2000_0000 // FLAG_RECEIVER_REPLACE_PENDING
            | 0x0400_0000 // FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT
            | 0x1000_0000; // FLAG_RECEIVER_FOREGROUND
        intent.package_name = package.map(str::to_owned);
        let duration = self
            .activity_manager_internal()?
            .boot_time_temp_allowlist_duration();
        let mut options = native_framework::native_broadcast_options::BroadcastOptions::make_basic();
        options.set_temporary_app_allowlist(duration, 0, 207, Some(""));
        let options = options
            .snapshot()
            .map_err(|error| AlarmError::IllegalState(error.to_string()))?;
        self.dependencies
            .framework
            .send_broadcast(SendBroadcastRequest {
                calling_package: "android".to_owned(),
                calling_feature_id: None,
                intent,
                owner_payload: Vec::new(),
                resolved_type: None,
                required_permissions: Vec::new(),
                excluded_permissions: Vec::new(),
                excluded_packages: Vec::new(),
                app_op: None,
                options: options.into(),
                result_to: None,
                initial_result: BroadcastResult::default(),
                ordered: false,
                sticky: false,
                user_id: user,
                broadcast_allow_list: None,
                timeout_exempt: false,
                share_identity: false,
            })
            .map(|_| ())
            .map_err(AlarmError::Broadcast)
    }

    /// DeviceConfig/AppStandby/TARE callbacks enter through the existing Alarm Handler. The
    /// replacement is atomic and existing rolling histories are retained with updated windows.
    pub fn update_constants(&self, constants: AlarmConstants) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        if constants.min_interval_millis <= 0
            || constants.max_interval_millis < constants.min_interval_millis
            || constants.max_alarms_per_uid < 500
            || constants.allow_while_idle_quota == 0
            || constants.allow_while_idle_compat_quota == 0
            || constants.max_device_idle_fuzz_millis < constants.min_device_idle_fuzz_millis
        {
            return Err(AlarmError::InvalidArgument(
                "invalid AlarmManager DeviceConfig snapshot".to_owned(),
            ));
        }
        let now = elapsed_realtime();
        {
            let mut state = self.lock_state()?;
            self.options
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .update_allowlist_duration(constants.allow_while_idle_whitelist_duration_millis);
            state.policy.update_windows(&constants);
            state.constants = constants;
        }
        self.reorder_all_policies(now)?;
        let state = self.lock_state()?;
        self.reschedule_kernel(state)
    }

    /// Removes alarms and quota state for a fully removed package.
    pub fn package_removed(
        &self,
        package: &str,
        uid: i32,
        replacing: bool,
    ) -> Result<(), AlarmError> {
        if replacing {
            return Ok(());
        }
        let _serial = self.lock_serial();
        self.lock_state()?
            .policy
            .remove_package(package, user_id(uid));
        // removeLocked(uid) protects system-UID alarms; the receiver still clears this package's
        // histories/priorities/statistics after that early return.
        if uid != SYSTEM_UID {
            self.remove_where_serialized(|alarm| alarm.uid == uid, RemovalReason::Undefined)?;
        }
        self.lock_state()?
            .priorities
            .remove(&Some(package.to_owned()));
        self.lock_state()?
            .broadcast_stats
            .retain(|(_, name), _| name.as_deref() != Some(package));
        Ok(())
    }

    /// Removes alarms whose PendingIntent creator package became unavailable.
    pub fn external_packages_unavailable(&self, packages: &[String]) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        for package in packages {
            self.remove_where_serialized(
                |alarm| alarm.matches_source_package(package),
                RemovalReason::Undefined,
            )?;
            self.lock_state()?.priorities.remove(&Some(package.clone()));
            self.lock_state()?
                .broadcast_stats
                .retain(|(_, name), _| name.as_deref() != Some(package));
        }
        Ok(())
    }

    /// Reports whether a PendingIntent creator currently owns a scheduled or deferred alarm.
    pub fn has_alarm_for_package(&self, package: &str, uid: i32) -> Result<bool, AlarmError> {
        self.look_for_package(Some(package), uid)
    }

    fn look_for_package(&self, package: Option<&str>, uid: i32) -> Result<bool, AlarmError> {
        let _serial = self.lock_serial();
        let state = self.lock_state()?;
        let matches = |alarm: &Alarm| -> Result<bool, AlarmError> {
            let package = package.ok_or_else(|| {
                AlarmError::IllegalState("NullPointerException: Alarm.matches packageName".into())
            })?;
            Ok(alarm.matches_source_package(package))
        };
        for alarm in state.store.as_list() {
            if matches(&alarm)? && alarm.creator_uid == uid {
                return Ok(true);
            }
        }
        if let Some(alarms) = state.pending_background.get(&uid) {
            for alarm in alarms {
                if matches(alarm)? {
                    return Ok(true);
                }
            }
        }
        for alarm in &state.pending_nonwakeup {
            if matches(alarm)? && alarm.creator_uid == uid {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Drops prioritized-delivery history for a removed UID.
    pub fn uid_removed(&self, uid: i32) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        let mut state = self.lock_state()?;
        state.policy.remove_uid_priority(uid);
        state.removal_history.remove(&uid);
        state.last_op_schedule_exact_alarm.remove(&uid);
        Ok(())
    }

    /// Re-evaluates all alarms after live standby, battery, idle, or TARE state changes.
    pub fn policy_changed(&self) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        let now = elapsed_realtime();
        self.reorder_all_policies(now)?;
        let state = self.lock_state()?;
        self.reschedule_kernel(state)
    }

    /// Grants and applies the configured temporary standby quota bump.
    pub fn temporary_quota_bump(&self, package: &str, user: i32) -> Result<(), AlarmError> {
        self.on_temporary_quota_bump(package, user)
    }

    /// Updates interactive state and flushes deferred non-wakeup alarms on screen-on.
    pub fn interactive_changed(&self, interactive: bool) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        {
            let mut state = self.lock_state()?;
            if state.interactive == interactive {
                return Ok(());
            }
            state.interactive = interactive;
        }
        let now = elapsed_realtime();
        let pending = {
            let mut state = self.lock_state()?;
            if interactive {
                if !state.pending_nonwakeup.is_empty() {
                    state.record_nonwakeup_delay(now);
                }
                // Original ArrayList copy retains the Alarm references while the pending list
                // remains visible to reentrant delivery callbacks until delivery has finished.
                state.pending_nonwakeup.clone()
            } else {
                state.noninteractive_start = now;
                Vec::new()
            }
        };
        // Original screen-on flush preserves the existing pending list order and generation.
        if !pending.is_empty() {
            self.deliver_alarms(pending, now)?;
            self.lock_state()?.pending_nonwakeup.clear();
        }
        if interactive {
            let mut state = self.lock_state()?;
            if state.noninteractive_start > 0 {
                state.noninteractive_time = state
                    .noninteractive_time
                    .max(now.wrapping_sub(state.noninteractive_start));
            }
            drop(state);
            // Original screen-on callback uses the same Intent/options, but no alarm completion.
            self.alarm_handler()
                .post_time_tick(self.self_ref.upgrade().expect("Alarm owner is alive"), None)?;
        }
        Ok(())
    }

    /// ForceAppStandbyListener.unblockAllUnrestrictedAlarms: query in original descending
    /// SparseArray/ArrayList order, committing each removal before the next external call.
    pub fn send_all_unrestricted_pending_background(&self) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        let mut deliver = Vec::new();
        let uids: Vec<_> = self
            .lock_state()?
            .pending_background
            .keys()
            .rev()
            .copied()
            .collect();
        for uid in uids {
            let count = self
                .lock_state()?
                .pending_background
                .get(&uid)
                .map_or(0, Vec::len);
            for index in (0..count).rev() {
                let alarm = self
                    .lock_state()?
                    .pending_background
                    .get(&uid)
                    .and_then(|alarms| alarms.get(index))
                    .cloned()
                    .ok_or_else(|| {
                        AlarmError::IllegalState("pending alarm list changed during query".into())
                    })?;
                if self.is_background_restricted(&alarm)? {
                    continue;
                }
                deliver.push(
                    self.lock_state()?
                        .pending_background
                        .get_mut(&uid)
                        .expect("pending alarm UID under mLock")
                        .remove(index),
                );
            }
            let mut state = self.lock_state()?;
            if state
                .pending_background
                .get(&uid)
                .map_or(false, Vec::is_empty)
            {
                state.pending_background.remove(&uid);
            }
        }
        if deliver.is_empty() {
            return Ok(());
        }
        self.deliver_pending_background(deliver, elapsed_realtime())
    }

    /// ForceAppStandbyListener's UID-active / package-unrestricted callbacks. The tracker has
    /// already made the decision: original sendPendingBackgroundAlarmsLocked does NOT requery.
    pub fn send_pending_background(
        &self,
        uid: i32,
        package: Option<&str>,
    ) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        let deliver = {
            let mut state = self.lock_state()?;
            let alarms = match state.pending_background.get_mut(&uid) {
                Some(alarms) if !alarms.is_empty() => alarms,
                _ => return Ok(()),
            };
            if let Some(package) = package {
                let mut deliver = Vec::new();
                for index in (0..alarms.len()).rev() {
                    if alarms[index].matches_source_package(package) {
                        deliver.push(alarms.remove(index));
                    }
                }
                if alarms.is_empty() {
                    state.pending_background.remove(&uid);
                }
                deliver
            } else {
                state
                    .pending_background
                    .remove(&uid)
                    .expect("pending UID under mLock")
            }
        };
        // Unlike the all-UID variant, an existing UID with no matching package still enters
        // delivery with an empty list (which can flush previously deferred non-wakeup alarms).
        self.deliver_pending_background(deliver, elapsed_realtime())
    }

    fn deliver_pending_background(
        &self,
        mut deliver: Vec<Alarm>,
        now: i64,
    ) -> Result<(), AlarmError> {
        let has_wakeup = deliver.iter().any(|alarm| alarm.wakeup);
        for alarm in &mut deliver {
            alarm.count = 1;
            if alarm.repeat_interval_millis > 0 {
                alarm.count = 1i64.wrapping_add(
                    now.wrapping_sub(alarm.requested_elapsed()) / alarm.repeat_interval_millis,
                ) as i32;
                self.reschedule_repeating(alarm, now)?;
            }
        }
        {
            let mut state = self.lock_state()?;
            if !has_wakeup && check_allow_nonwakeup_delay(&state, now) {
                state.defer_nonwakeup(&mut deliver, now);
                return Ok(());
            }
            if !state.pending_nonwakeup.is_empty() {
                deliver.append(&mut state.pending_nonwakeup);
                state.record_nonwakeup_delay(now);
            }
        }
        self.calculate_delivery_priorities(&mut deliver, false)?;
        sort_for_dispatch(&mut deliver);
        self.deliver_alarms(deliver, now)?;
        Ok(())
    }

    fn reorder_all_policies(&self, now: i64) -> Result<(), AlarmError> {
        let alarms = self.lock_state()?.store.as_list();
        let mut facts = BTreeMap::new();
        for alarm in &alarms {
            facts.insert(alarm.id, self.policy_facts(alarm)?);
        }
        let mut state = self.lock_state()?;
        let constants = state.constants.clone();
        let parole = state.app_standby_parole;
        let idle_id = state.pending_idle_until;
        let idle_until = idle_id
            .and_then(|id| alarms.iter().find(|alarm| alarm.id == id))
            .map(|alarm| alarm.when_elapsed);
        let State { policy, store, .. } = &mut *state;
        let policy = &mut *policy;
        store.update_deliveries(|alarm| {
            let Some(alarm_facts) = facts.get(&alarm.id).copied() else {
                return false;
            };
            let old = (alarm.when_elapsed, alarm.max_when_elapsed);
            policy.apply(
                alarm,
                alarm_facts,
                &constants,
                now,
                if Some(alarm.id) == idle_id {
                    None
                } else {
                    idle_until
                },
                parole,
            );
            old != (alarm.when_elapsed, alarm.max_when_elapsed)
        });
        Ok(())
    }

    fn schedule_next_alarm_clock_changed(&self, changed_users: Vec<i32>) -> Result<(), AlarmError> {
        for _user in changed_users {
            // Preserve one remove/send pair per changed user. An AlarmThread can race the
            // main Looper between pairs even though it cannot enter mLock until we release it.
            self.alarm_handler().schedule_next_alarm_clock_changed(
                self.self_ref
                    .upgrade()
                    .expect("Alarm owner is alive while scheduling clocks"),
            )?;
        }
        Ok(())
    }

    fn send_next_alarm_clock_changed(&self) -> Result<(), AlarmError> {
        // AlarmHandler message 2 snapshots/clears under mLock, then performs Settings and
        // broadcast effects on its own Looper without that lock. Changes arriving during an
        // effect enqueue another message and are not lost or folded into this snapshot.
        let pending = {
            let _serial = self.lock_serial();
            let mut state = self.lock_state()?;
            let users = std::mem::take(&mut state.pending_next_alarm_clock_changed_for_user);
            users
                .into_iter()
                .map(|user| (user, state.next_alarm_clock_for_user.get(&user).cloned()))
                .collect::<Vec<_>>()
        };
        for (user, alarm) in pending {
            self.handler_effects
                .get()
                .ok_or_else(|| {
                    AlarmError::IllegalState(
                        "Alarm Handler effects are not yet available".to_owned(),
                    )
                })?
                .next_alarm_clock_changed(user, alarm.as_ref())?;
        }
        Ok(())
    }
}

fn refresh_idle_markers(state: &mut State) {
    let alarms = state.store.as_list();
    if state
        .pending_idle_until
        .map_or(false, |id| !alarms.iter().any(|alarm| alarm.id == id))
    {
        state.pending_idle_until = None;
    }
    state.next_wake_from_idle = alarms
        .iter()
        .filter(|alarm| alarm.flags & FLAG_WAKE_FROM_IDLE != 0)
        .min_by_key(|alarm| alarm.when_elapsed)
        .map(|alarm| alarm.id);
}

fn adjust_idle_until_for_next_wake(state: &mut State) -> bool {
    let Some(idle_id) = state.pending_idle_until else { return false; };
    let next_wake = state
        .next_wake_from_idle
        .and_then(|id| {
            state
                .store
                .as_list()
                .into_iter()
                .find(|alarm| alarm.id == id)
        })
        .map(|alarm| alarm.when_elapsed);
    let constants = state.constants.clone();
    state.store.update_deliveries(|alarm| {
        alarm.id == idle_id && adjust_idle_until_time(alarm, next_wake, &constants)
    })
}

fn adjust_idle_until_time(
    alarm: &mut Alarm,
    next_wake: Option<i64>,
    constants: &AlarmConstants,
) -> bool {
    if alarm.flags & FLAG_IDLE_UNTIL == 0 {
        return false;
    }
    let requested = convert_to_elapsed(alarm.original_when_millis, alarm.alarm_type);
    let changed = alarm.set_policy_elapsed(POLICY_REQUESTER, requested);
    let Some(next_wake) = next_wake else { return changed; };
    if alarm.when_elapsed < next_wake.wrapping_sub(constants.min_device_idle_fuzz_millis) {
        return changed;
    }
    let now = elapsed_realtime();
    let futurity = next_wake.wrapping_sub(now);
    let requester_time = if futurity <= constants.min_device_idle_fuzz_millis {
        now
    } else {
        // ThreadLocalRandom is a Java implementation mechanism; preserve its uniform interval
        // and thread-local generator, not the former deterministic Alarm-ID/clock substitute.
        use rand::Rng;
        let upper = constants
            .max_device_idle_fuzz_millis
            .min(futurity)
            .wrapping_add(1);
        let fuzz = rand::thread_rng().gen_range(constants.min_device_idle_fuzz_millis..upper);
        next_wake.wrapping_sub(fuzz)
    };
    alarm.set_policy_elapsed(POLICY_REQUESTER, requester_time);
    true
}

fn recompute_alarm_clocks(state: &mut State) -> Vec<i32> {
    let mut next = BTreeMap::new();
    for alarm in state.store.as_list() {
        if let Some(info) = alarm.alarm_clock {
            let user = user_id(alarm.uid);
            match next.entry(user) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(info);
                }
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    // The original loop can retain the previously reported object when it
                    // occurs later in the sorted store at the same/earlier alarm-clock time.
                    if let Some(current) = state.next_alarm_clock_for_user.get(&user) {
                        if info == *current
                            && current.trigger_wall_time_millis()
                                <= entry.get().trigger_wall_time_millis()
                        {
                            entry.insert(current.clone());
                        }
                    }
                }
            }
        }
    }
    let users: BTreeSet<_> = state
        .next_alarm_clock_for_user
        .keys()
        .chain(next.keys())
        .copied()
        .collect();
    let mut changed = Vec::new();
    for user in users {
        if state.next_alarm_clock_for_user.get(&user) != next.get(&user) {
            state.pending_next_alarm_clock_changed_for_user.insert(user);
            changed.push(user);
        }
    }
    state.next_alarm_clock_for_user = next;
    changed
}

fn sort_for_dispatch(alarms: &mut [Alarm]) {
    native_framework::native_arrays::stable_sort_by(alarms, |left, right| {
        let left_idle = left.flags & FLAG_IDLE_UNTIL != 0;
        let right_idle = right.flags & FLAG_IDLE_UNTIL != 0;
        right_idle
            .cmp(&left_idle)
            .then_with(|| {
                left.priority_class
                    .as_ref()
                    .expect("delivery priorities calculated")
                    .priority()
                    .cmp(
                        &right
                            .priority_class
                            .as_ref()
                            .expect("delivery priorities calculated")
                            .priority(),
                    )
            })
            .then_with(|| left.requested_elapsed().cmp(&right.requested_elapsed()))
    });
}

fn dispatch_priority(alarm: &Alarm, time_tick: Option<&binder::SpIBinder>) -> i32 {
    // Original a.listener == mTimeTickTrigger; neither UID nor a caller-supplied tag is identity.
    if matches!(&alarm.target, DeliveryTarget::DirectListener { listener } if Some(listener) == time_tick)
    {
        0
    } else if alarm.wakeup {
        1
    } else {
        2
    }
}

fn current_nonwakeup_fuzz(state: &State, now: i64) -> i64 {
    let noninteractive = now.wrapping_sub(state.noninteractive_start);
    if noninteractive < 5 * 60_000 {
        2 * 60_000
    } else if noninteractive < 30 * 60_000 {
        15 * 60_000
    } else {
        60 * 60_000
    }
}

fn check_allow_nonwakeup_delay(state: &State, now: i64) -> bool {
    state.constants.delay_nonwakeup_while_screen_off
        && !state.interactive
        && state.last_alarm_delivery > 0
        && (state.pending_nonwakeup.is_empty() || state.next_nonwakeup_delivery >= now)
        && now.wrapping_sub(state.last_alarm_delivery) <= current_nonwakeup_fuzz(state, now)
}
