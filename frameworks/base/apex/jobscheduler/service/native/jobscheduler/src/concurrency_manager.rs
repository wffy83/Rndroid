// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobConcurrencyManager's eager constructor, phase-500 edges, and phase-600 execution pool.
//! Running-context replacement still gates when its original selection would be reached.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(target_os = "android")]
use native_framework::native_activity_manager_framework_client;
#[cfg(target_os = "android")]
use native_framework::native_intent;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;
#[cfg(target_os = "android")]
use native_framework::native_mem_info_reader;

use crate::native_job_store::{job_package_tracker::JobPackageTracker,
    job_service_context::JobServiceContext,
    service::{JobSchedulerService, ServiceError}, StoredJob};
use binder::SpIBinder;
use crate::native_battery_stats_device_idle::BatteryStatsServiceClient;
use native_activity_manager_framework_client::{is_low_ram_device_static,
    get_memory_trim_level, register_user_switch_observer};
use native_activity_manager_framework_client::user_switch::{synchronous_observer,
    SynchronousUserSwitchCallbacks};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeApplicationContext, NativeBroadcastReceiver, NativeBroadcastReceiverObject,
    NativeContextPowerManager, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use native_device_config_read::{DeviceConfigPropertiesExt, NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_expresslog_counter::histogram::{Histogram, UniformOptions};
use native_handler_runtime::{uptime_millis, CallbackFailure, CallbackToken, Handler,
    MessageOptions, TypedEventDispatcher, TypedHandler};
use native_intent::IntentFilter;
use crate::native_job_store::notification_coordinator::JobNotificationCoordinator;
use native_mem_info_reader::MemInfoReader;
use native_monitor_client::Monitor;
use native_system_clock_client::elapsed_realtime;
use crate::native_user_manager_internal::UserManagerInternal;
use once_cell::sync::OnceCell;
use std::{collections::BTreeMap, sync::{Arc, Mutex, Weak}};

use crate::native_job_store::resource_ids;

const SCREEN_ON: &str = "android.intent.action.SCREEN_ON";
const SCREEN_OFF: &str = "android.intent.action.SCREEN_OFF";
const DEVICE_IDLE_MODE_CHANGED: &str = "android.os.action.DEVICE_IDLE_MODE_CHANGED";
const POWER_SAVE_MODE_CHANGED: &str = "android.os.action.POWER_SAVE_MODE_CHANGED";
const TAG: &str = "JobScheduler.Concurrency";
const NUM_WORK_TYPES: usize = 7;
const WORK_TYPE_NONE: i32 = 0;
const WORK_TYPE_TOP: i32 = 1;
const WORK_TYPE_FGS: i32 = 1 << 1;
const WORK_TYPE_UI: i32 = 1 << 2;
const WORK_TYPE_EJ: i32 = 1 << 3;
const WORK_TYPE_BG: i32 = 1 << 4;
const WORK_TYPE_BGUSER_IMPORTANT: i32 = 1 << 5;
const WORK_TYPE_BGUSER: i32 = 1 << 6;
static WORK_CONFIGS: OnceCell<Mutex<[[WorkTypeConfig; 4]; 2]>> = OnceCell::new();
static CONCURRENCY_HISTOGRAM: OnceCell<Histogram> = OnceCell::new();

/// One of the eight original screen-state/memory-trim WorkTypeConfig instances. The constructor
/// applies an empty DeviceConfig.Properties snapshot; later updates reuse this same object.
#[derive(Clone)]
struct WorkTypeConfig {
    identifier: &'static str,
    default_max_total: i32,
    default_min_ratio: [f32; NUM_WORK_TYPES],
    default_max_ratio: [f32; NUM_WORK_TYPES],
    max_total: i32,
    min_reserved: [i32; NUM_WORK_TYPES],
    absolute_max: [i32; NUM_WORK_TYPES],
}

impl WorkTypeConfig {
    fn new(identifier: &'static str, steady_limit: i32, default_total: i32,
        min_ratio: [f32; NUM_WORK_TYPES], max_ratio: [f32; NUM_WORK_TYPES]) -> Self {
        let default_max_total = default_total.min(steady_limit);
        let reserved = (0..NUM_WORK_TYPES).rev().map(|index| {
            let ratio = min_ratio[index];
            assert!((0.0..1.0).contains(&ratio),
                "invalid default minimum work-type ratio for {identifier}");
            (default_max_total as f32 * ratio) as i32
        }).sum::<i32>();
        assert!(default_max_total >= 0 && reserved <= default_max_total,
            "invalid default work-type reservations for {identifier}");
        for index in (0..NUM_WORK_TYPES).rev() {
            let maximum = max_ratio[index];
            assert!(maximum > 0.0 && maximum >= min_ratio[index],
                "invalid default maximum work-type ratio for {identifier}");
        }
        let mut value = Self { identifier, default_max_total,
            default_min_ratio: min_ratio, default_max_ratio: max_ratio,
            max_total: 0, min_reserved: [0; NUM_WORK_TYPES],
            absolute_max: [0; NUM_WORK_TYPES] };
        value.apply_default(steady_limit);
        value
    }

    fn apply_default(&mut self, steady_limit: i32) {
        self.max_total = self.default_max_total.min(steady_limit).max(1);
        for index in 0..NUM_WORK_TYPES {
            self.absolute_max[index] = (self.max_total as f32
                * self.default_max_ratio[index].min(1.0)) as i32;
            self.absolute_max[index] = self.absolute_max[index].max(1);
        }
        let mut remaining = self.max_total;
        for (index, reserved) in self.min_reserved.iter_mut().enumerate() {
            let lower = if index == 0 { 1 } else { 0 };
            let upper = self.absolute_max[index].min(remaining);
            let proposed = (self.max_total as f32
                * self.default_min_ratio[index].min(1.0)) as i32;
            *reserved = proposed.min(upper).max(lower);
            remaining -= *reserved;
        }
    }

    fn update(&mut self, properties: &NativeDeviceConfigProperties, steady_limit: i32) {
        const SUFFIXES: [&str; NUM_WORK_TYPES] =
            ["top_", "fgs_", "ui_", "ej_", "bg_", "bguser_important_", "bguser_"];
        self.max_total = properties.get_int(
            &format!("concurrency_max_total_{}", self.identifier), self.default_max_total)
            .min(steady_limit).max(1);
        for (index, suffix) in SUFFIXES.iter().enumerate() {
            let ratio = properties.get_float(&format!(
                "concurrency_max_ratio_{suffix}{}", self.identifier),
                self.default_max_ratio[index]);
            // Java Math.min propagates NaN; an int cast of NaN then yields zero.
            let ratio = if ratio.is_nan() { ratio } else { ratio.min(1.0) };
            self.absolute_max[index] = ((self.max_total as f32 * ratio) as i32).max(1);
        }
        let mut remaining = self.max_total;
        for (index, suffix) in SUFFIXES.iter().enumerate() {
            let ratio = properties.get_float(&format!(
                "concurrency_min_ratio_{suffix}{}", self.identifier),
                self.default_min_ratio[index]);
            let ratio = if ratio.is_nan() { ratio } else { ratio.min(1.0) };
            let lower = if index == 0 { 1 } else { 0 };
            let upper = self.absolute_max[index].min(remaining);
            let count = (self.max_total as f32 * ratio) as i32;
            self.min_reserved[index] = count.min(upper).max(lower);
            remaining -= self.min_reserved[index];
        }
    }
}

struct ConcurrencyConfig {
    steady_limit: i32,
    pkg_ej_limit: i32,
    pkg_regular_limit: i32,
    max_wait_bypass: bool,
    max_wait_ui_ms: i64,
    max_wait_ej_ms: i64,
    max_wait_regular_ms: i64,
}

impl ConcurrencyConfig {
    fn defaults(steady_limit: i32) -> Self {
        Self { steady_limit, pkg_ej_limit: 3, pkg_regular_limit: steady_limit / 2,
            max_wait_bypass: true, max_wait_ui_ms: 300_000,
            max_wait_ej_ms: 300_000, max_wait_regular_ms: 1_800_000 }
    }
}

fn default_work_configs(limit: i32) -> [[WorkTypeConfig; 4]; 2] {
    const ONE: [f32; NUM_WORK_TYPES] = [1.0; NUM_WORK_TYPES];
    let mut on_normal_max = ONE;
    on_normal_max[4] = 0.5; on_normal_max[5] = 0.25; on_normal_max[6] = 0.2;
    let mut on_moderate_max = ONE;
    on_moderate_max[4] = 0.4; on_moderate_max[5] = 0.1; on_moderate_max[6] = 0.1;
    let mut on_low_max = ONE;
    on_low_max[4] = 1.0 / 3.0; on_low_max[5] = 1.0 / 6.0;
    on_low_max[6] = 1.0 / 6.0;
    let mut on_critical_max = ONE;
    on_critical_max[4] = 1.0 / 6.0; on_critical_max[5] = 1.0 / 6.0;
    on_critical_max[6] = 1.0 / 6.0;
    let mut off_normal_max = ONE;
    off_normal_max[4] = 0.6; off_normal_max[5] = 0.2; off_normal_max[6] = 0.2;
    let mut off_moderate_max = ONE;
    off_moderate_max[4] = 0.5; off_moderate_max[5] = 0.1; off_moderate_max[6] = 0.1;
    let mut off_low_max = ONE;
    off_low_max[4] = 0.25; off_low_max[5] = 0.1; off_low_max[6] = 0.1;
    let mut off_critical_max = ONE;
    off_critical_max[4] = 0.1; off_critical_max[5] = 0.1; off_critical_max[6] = 0.1;
    [
        [WorkTypeConfig::new("screen_on_normal", limit, limit * 3 / 4,
            [0.4, 0.2, 0.1, 0.1, 0.05, 0.05, 0.0], on_normal_max),
        WorkTypeConfig::new("screen_on_moderate", limit, limit / 2,
            [0.4, 0.1, 0.1, 0.1, 0.1, 0.1, 0.0], on_moderate_max),
        WorkTypeConfig::new("screen_on_low", limit, limit * 4 / 10,
            [0.6, 0.1, 0.1, 0.1, 0.0, 0.0, 0.0], on_low_max),
        WorkTypeConfig::new("screen_on_critical", limit, limit * 4 / 10,
            [0.7, 0.1, 0.1, 0.05, 0.0, 0.0, 0.0], on_critical_max)],
        [WorkTypeConfig::new("screen_off_normal", limit, limit,
            [0.3, 0.2, 0.2, 0.15, 0.1, 0.05, 0.0], off_normal_max),
        WorkTypeConfig::new("screen_off_moderate", limit, limit * 9 / 10,
            [0.3, 0.2, 0.2, 0.15, 0.1, 0.05, 0.0], off_moderate_max),
        WorkTypeConfig::new("screen_off_low", limit, limit * 6 / 10,
            [0.3, 0.15, 0.15, 0.1, 0.05, 0.05, 0.0], off_low_max),
        WorkTypeConfig::new("screen_off_critical", limit, limit * 4 / 10,
            [0.3, 0.1, 0.1, 0.05, 0.0, 0.0, 0.0], off_critical_max)]
    ]
}

/// The original WorkCountTracker's seven SparseIntArray keys are the ascending one-hot
/// work-type bits. Fixed arrays preserve that iteration order without owning a second policy.
struct WorkCountTracker {
    max_total: i32,
    min_reserved: [i32; NUM_WORK_TYPES],
    absolute_max: [i32; NUM_WORK_TYPES],
    recycled_reserved: [i32; NUM_WORK_TYPES],
    actually_reserved: [i32; NUM_WORK_TYPES],
    pending: [i32; NUM_WORK_TYPES],
    running: [i32; NUM_WORK_TYPES],
    running_seen: [bool; NUM_WORK_TYPES],
    starting: [i32; NUM_WORK_TYPES],
    unspecialized_remaining: i32,
}

impl Default for WorkCountTracker {
    fn default() -> Self {
        Self { max_total: 0, min_reserved: [0; NUM_WORK_TYPES],
            absolute_max: [0; NUM_WORK_TYPES], recycled_reserved: [0; NUM_WORK_TYPES],
            actually_reserved: [0; NUM_WORK_TYPES], pending: [0; NUM_WORK_TYPES],
            running: [0; NUM_WORK_TYPES], running_seen: [false; NUM_WORK_TYPES],
            starting: [0; NUM_WORK_TYPES],
            unspecialized_remaining: 0 }
    }
}

impl WorkCountTracker {
    fn index(work_type: i32) -> Option<usize> {
        if work_type > 0 && work_type.count_ones() == 1 {
            let index = work_type.trailing_zeros() as usize;
            (index < NUM_WORK_TYPES).then_some(index)
        } else { None }
    }

    fn set_config(&mut self, max_total: i32,
        min_reserved: [i32; NUM_WORK_TYPES], absolute_max: [i32; NUM_WORK_TYPES]) {
        self.max_total = max_total;
        self.min_reserved = min_reserved;
        self.absolute_max = absolute_max;
        self.unspecialized_remaining = max_total;
        for (index, reserved) in min_reserved.iter().enumerate() {
            if self.running_seen[index] {
                self.unspecialized_remaining -= self.running[index].max(*reserved);
            }
        }
    }

    fn reset_counts(&mut self) {
        self.actually_reserved = [0; NUM_WORK_TYPES];
        self.pending = [0; NUM_WORK_TYPES];
        self.running = [0; NUM_WORK_TYPES];
        self.running_seen = [false; NUM_WORK_TYPES];
        self.starting = [0; NUM_WORK_TYPES];
    }

    fn increment_running(&mut self, work_type: i32) {
        if let Some(index) = Self::index(work_type) {
            self.running[index] = self.running[index].wrapping_add(1);
            self.running_seen[index] = true;
        }
    }

    fn adjust_pending(&mut self, work_types: i32, adjustment: i32) -> usize {
        let mut changed = 0;
        for index in 0..NUM_WORK_TYPES {
            if work_types & (1 << index) != 0 {
                self.pending[index] = self.pending[index].wrapping_add(adjustment);
                changed += 1;
            }
        }
        changed
    }

    fn increment_pending(&mut self, work_types: i32) {
        self.adjust_pending(work_types, 1);
    }

    fn decrement_pending(&mut self, work_types: i32) {
        if self.adjust_pending(work_types, -1) > 1 {
            for index in 0..NUM_WORK_TYPES {
                if work_types & (1 << index) != 0 {
                    self.maybe_adjust_reservations(index);
                }
            }
        }
    }

    fn stage_job(&mut self, work_type: i32, all_work_types: i32) {
        let Some(index) = Self::index(work_type) else { return; };
        self.starting[index] = self.starting[index].wrapping_add(1);
        self.decrement_pending(all_work_types);
        if self.starting[index] + self.running[index] > self.actually_reserved[index] {
            self.unspecialized_remaining -= 1;
        }
    }

    fn staged_job_failed(&mut self, work_type: i32) {
        let Some(index) = Self::index(work_type) else { return; };
        if self.starting[index] == 0 {
            log::error!("# staged jobs for {work_type} went negative");
            return;
        }
        self.starting[index] -= 1;
        self.maybe_adjust_reservations(index);
    }

    fn maybe_adjust_reservations(&mut self, index: usize) {
        let remaining = self.min_reserved[index].max(self.running[index]
            + self.starting[index] + self.pending[index]);
        if remaining >= self.actually_reserved[index] { return; }
        self.actually_reserved[index] = remaining;
        let recipient = (0..NUM_WORK_TYPES).find(|&candidate| {
            let total = self.running[candidate] + self.starting[candidate]
                + self.pending[candidate];
            self.actually_reserved[candidate] < self.absolute_max[candidate]
                && total > self.actually_reserved[candidate]
        });
        if let Some(candidate) = recipient { self.actually_reserved[candidate] += 1; }
        else { self.unspecialized_remaining += 1; }
    }

    fn job_started(&mut self, work_type: i32) {
        let Some(index) = Self::index(work_type) else { return; };
        self.running[index] += 1;
        self.running_seen[index] = true;
        if self.starting[index] == 0 {
            log::error!("# started jobs for {work_type} went negative");
        } else { self.starting[index] -= 1; }
    }

    fn job_finished(&mut self, work_type: i32) {
        let Some(index) = Self::index(work_type) else { return; };
        if self.running[index] <= 0 {
            log::error!("# running jobs for {work_type} went negative");
            return;
        }
        self.running[index] -= 1;
        self.maybe_adjust_reservations(index);
    }

    fn count_done(&mut self) {
        self.unspecialized_remaining = self.max_total;
        for index in 0..NUM_WORK_TYPES {
            self.recycled_reserved[index] = self.running[index];
            self.unspecialized_remaining -= self.running[index];
        }
        for index in 0..NUM_WORK_TYPES {
            let count = self.running[index] + self.pending[index];
            let fill = self.unspecialized_remaining.min(count)
                .min(self.min_reserved[index] - self.recycled_reserved[index]).max(0);
            self.recycled_reserved[index] += fill;
            self.unspecialized_remaining -= fill;
        }
        for index in 0..NUM_WORK_TYPES {
            let count = self.running[index] + self.pending[index];
            let extra = self.unspecialized_remaining.min(
                self.absolute_max[index].min(count) - self.recycled_reserved[index]).max(0);
            self.actually_reserved[index] = self.recycled_reserved[index] + extra;
            self.unspecialized_remaining -= extra;
        }
    }

    fn can_job_start(&self, work_types: i32) -> i32 {
        for index in 0..NUM_WORK_TYPES {
            let work_type = 1 << index;
            if work_types & work_type == 0 { continue; }
            let maximum = self.absolute_max[index].min(self.actually_reserved[index]
                + self.unspecialized_remaining);
            if self.running[index] + self.starting[index] < maximum { return work_type; }
        }
        WORK_TYPE_NONE
    }

    fn can_job_start_replacing(&mut self, work_types: i32, replacing: i32) -> i32 {
        let Some(index) = Self::index(replacing) else { return self.can_job_start(work_types); };
        if self.running[index] <= 0 { return self.can_job_start(work_types); }
        self.running[index] -= 1;
        self.unspecialized_remaining += 1;
        let result = self.can_job_start(work_types);
        self.running[index] += 1;
        self.unspecialized_remaining -= 1;
        result
    }

    fn over_type_limit(&self, work_type: i32) -> bool {
        Self::index(work_type).map_or(false, |index|
            self.running[index] > self.absolute_max[index])
    }

    fn pending_count(&self, work_type: i32) -> i32 {
        Self::index(work_type).map_or(0, |index| self.pending[index])
    }
}

struct RampDispatcher(Mutex<Weak<JobConcurrencyManager>>);
impl TypedEventDispatcher<()> for RampDispatcher {
    fn dispatch(&self, event: ()) {
        self.try_dispatch(event).expect("JobConcurrencyManager screen-off ramp failed");
    }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        let owner = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
        owner.map_or(Ok(()), |owner| owner.ramp_for_screen_off()
            .map_err(CallbackFailure::new))
    }
}

struct PowerReceiver(Arc<JobConcurrencyManager>);
impl NativeBroadcastReceiver for PowerReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        self.0.on_power_broadcast(delivery.intent.action.as_deref()).map_err(|error|
            ReceiverCallbackError::Original(CallbackFailure::new(error)))
    }
}

struct GraceObserver(Arc<JobConcurrencyManager>);
impl SynchronousUserSwitchCallbacks for GraceObserver {
    fn on_user_switching(&self, _: i32) -> binder::Result<()> { Ok(()) }
    fn on_user_switch_complete(&self, new_user: i32) -> binder::Result<()> {
        self.0.on_user_switch_complete(new_user).map_err(|error|
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(&error.to_string())))
    }
}

struct InteractiveState {
    current: bool,
    effective: bool,
    last_screen_on_elapsed: i64,
    last_screen_off_elapsed: i64,
    screen_off_adjustment_delay_ms: i64,
}

struct GracePeriodState {
    current_user: i32,
    expiration: BTreeMap<i32, i64>,
}

struct SystemState {
    next_refresh_uptime: i64,
    last_trim_level: i32,
    selected_screen: usize,
    selected_trim: usize,
}

#[derive(Default)]
struct PackageStats {
    running_regular: i32,
    running_ej: i32,
    staged_regular: i32,
    staged_ej: i32,
}

impl PackageStats {
    fn stage(&mut self, expedited: bool) {
        if expedited { self.staged_ej += 1; } else { self.staged_regular += 1; }
    }

    fn unstage(&mut self, expedited: bool) {
        if expedited { self.staged_ej -= 1; } else { self.staged_regular -= 1; }
    }

    fn started(&mut self, expedited: bool) {
        if expedited { self.running_ej += 1; } else { self.running_regular += 1; }
    }

    fn finished(&mut self, expedited: bool) {
        if expedited { self.running_ej -= 1; } else { self.running_regular -= 1; }
    }

    fn idle(&self) -> bool {
        self.running_ej <= 0 && self.running_regular <= 0
    }
}

/// Created by JobSchedulerService before StandbyTracker, CountQuotaTracker, LocalService
/// publication, and JobStore.initAsync. The nullable Notification/User LocalServices stay
/// nullable exactly as in their original constructors; neither is replaced by a local owner.
pub(crate) struct JobConcurrencyManager {
    lock: Arc<Monitor>,
    handler: Handler,
    ramp_handler: TypedHandler<()>,
    ramp_callback: CallbackToken,
    service: Mutex<Weak<JobSchedulerService>>,
    power: Mutex<Option<NativeContextPowerManager>>,
    receiver: Mutex<Option<NativeRegisteredReceiver>>,
    observer: Mutex<Option<SpIBinder>>,
    pub(crate) notification_coordinator: JobNotificationCoordinator,
    _user_manager: Option<UserManagerInternal>,
    grace: Mutex<GracePeriodState>,
    grace_period_ms: i32,
    _restrict_background_user: bool,
    system_state: Mutex<SystemState>,
    default_steady_limit: i32,
    config: Mutex<ConcurrencyConfig>,
    work_count: Mutex<WorkCountTracker>,
    idle_contexts: Mutex<Vec<Arc<JobServiceContext>>>,
    active_contexts: Mutex<Vec<Arc<JobServiceContext>>>,
    running_jobs: Mutex<Vec<StoredJob>>,
    active_package_stats: Mutex<BTreeMap<(i32, String), PackageStats>>,
    interactive: Mutex<InteractiveState>,
}

impl JobConcurrencyManager {
    pub(crate) fn should_stop_running_job(&self, service: &JobSchedulerService,
        context: &Arc<JobServiceContext>) -> Result<Option<&'static str>, ServiceError> {
        let Some(job) = context.running_job() else { return Ok(None); };
        if context.remaining_guaranteed_time_ms(elapsed_realtime()) > 0 { return Ok(None); }
        let power = self.power.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or(ServiceError::Incomplete(
                "JobConcurrencyManager Context PowerManager"))?;
        if power.is_power_save_mode().map_err(ServiceError::ConcurrencyBinder)? {
            return Ok(Some("battery saver"));
        }
        if power.is_device_idle_mode().map_err(ServiceError::ConcurrencyBinder)? {
            return Ok(Some("deep doze"));
        }
        if service.running_job_restricted(&job)? {
            return Err(ServiceError::Incomplete(
                "JCM restricted running JobRestriction stop reason"));
        }
        self.update_counter_config()?;
        let work_type = context.running_work_type();
        let counts = self.work_count.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.running_jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .len() as i32 > counts.max_total || counts.over_type_limit(work_type) {
            return Ok(Some("too many jobs running"));
        }
        if service.pending_queue_size() == 0 { return Ok(None); }
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order(
                "JobStatus runtime before overtime preemption"))?.clone();
        if runtime.started_as_expedited_job || Self::treated_as_expedited(&job)? {
            if work_type == WORK_TYPE_BGUSER || work_type == WORK_TYPE_BGUSER_IMPORTANT {
                if counts.pending_count(WORK_TYPE_BGUSER_IMPORTANT) > 0 {
                    return Ok(Some("blocking bg-user-important queue"));
                }
                if counts.pending_count(WORK_TYPE_EJ) > 0 {
                    return Ok(Some("blocking EJ queue"));
                }
            } else if counts.pending_count(WORK_TYPE_EJ) > 0 {
                return Ok(Some("blocking EJ queue"));
            }
            return Ok(None);
        }
        if counts.pending_count(work_type) > 0 {
            return Ok(Some("blocking same-work-type queue"));
        }
        drop(counts);
        let mut remaining = (1 << NUM_WORK_TYPES) - 1;
        for pending in service.pending_jobs_in_order() {
            let work_types = self.job_work_types(&pending)?;
            if work_types & remaining != 0 && self.work_count.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .can_job_start_replacing(work_types, work_type) != WORK_TYPE_NONE {
                return Ok(Some("blocking other pending jobs"));
            }
            remaining &= !work_types;
            if remaining == 0 { break; }
        }
        Ok(None)
    }

    pub(crate) fn remove_notification_association(&self,
        worker: &Arc<JobServiceContext>, stop_reason: i32, job: &StoredJob)
        -> Result<(), ServiceError> {
        self.notification_coordinator.remove(worker, stop_reason, Some(job))
            .map_err(ServiceError::JobBinder)
    }

    pub(crate) fn is_job_running(&self, job: &StoredJob) -> bool {
        self.running_jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().any(|running| Arc::ptr_eq(&running.runtime, &job.runtime))
    }

    pub(crate) fn has_non_doze_running_jobs(&self) -> bool {
        self.running_jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().any(|job| {
                let fields = job.info.fields();
                let runtime = job.runtime.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(runtime) = runtime.as_ref() else { return true; };
                let requested_ej = fields.flags & (1 << 4) != 0;
                let expedited = requested_ej && runtime.expedited_quota_approved
                    && runtime.expedited_tare_approved;
                let user_initiated = fields.flags & (1 << 5) != 0
                    && job.internal_flags & ((1 << 1) | (1 << 2)) == 0;
                !(runtime.app_has_doze_exemption || fields.flags & 1 != 0
                    || user_initiated || (expedited && runtime.dynamic & (1 << 25) == 0))
            })
    }

    pub(crate) fn stop_non_ready_active_jobs(&self, service: &JobSchedulerService)
        -> Result<(), ServiceError> {
        let contexts = self.active_contexts.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for context in contexts {
            let Some(job) = context.running_job() else { continue; };
            if !service.job_status_ready_for_controller(&job)? {
                let reason = job.runtime.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                    .ok_or(ServiceError::Order("JobStatus runtime before active stop"))?
                    .reason_ready_to_unready;
                if job.standby_bucket() == 5 && reason == 12 {
                    context.cancel_executing_job(reason, 6,
                        Some("cancelled due to restricted bucket"))?;
                } else {
                    context.cancel_executing_job(reason, 1,
                        Some("cancelled due to unsatisfied constraints"))?;
                }
            } else if service.running_job_restricted(&job)? {
                context.cancel_executing_job(4, 5, Some("restricted due to thermal"))?;
            }
        }
        Ok(())
    }

    /// MaybeReadyJobQueueFunctor's changed-job path stops the exact running JobStatus object,
    /// not another same-key replacement already present in JobStore.
    pub(crate) fn stop_job_on_service_context(&self, job: &StoredJob, stop_reason: i32,
        internal_reason: i32, debug_reason: &str) -> Result<bool, ServiceError> {
        if !self.is_job_running(job) { return Ok(false); }
        let contexts = self.active_contexts.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for context in contexts {
            if context.running_job().as_ref().map_or(false, |running|
                Arc::ptr_eq(&running.runtime, &job.runtime)) {
                context.cancel_executing_job(stop_reason, internal_reason,
                    Some(debug_reason))?;
                return Ok(true);
            }
        }
        native_log_wtf::wtf_stack(native_log_wtf::SYSTEM, TAG,
            "Couldn't find running job on a context");
        self.running_jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|running| !Arc::ptr_eq(&running.runtime, &job.runtime));
        Ok(false)
    }

    pub(crate) fn assign_jobs_to_contexts(&self, service: &JobSchedulerService)
        -> Result<(), ServiceError> {
        if service.pending_queue_size() == 0 { return Ok(()); }
        self.update_counter_config()?;
        let pending = service.pending_jobs_in_order();
        let active = self.active_contexts.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        {
            let mut counts = self.work_count.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            counts.reset_counts();
            // The original updates all non-running JobStatus biases before it examines active
            // contexts. This also fixes the one JobStatus field used by package load factor.
            for job in &pending {
                if self.is_job_running(job) { continue; }
                let bias = service.evaluate_job_bias(job);
                job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_mut().ok_or(ServiceError::Order(
                        "JobStatus runtime before assignment bias"))?
                    .last_evaluated_bias = bias;
                counts.increment_pending(self.job_work_types(job)?);
            }
            for context in &active {
                if context.running_job().is_some() {
                    counts.increment_running(context.running_work_type());
                }
            }
            counts.count_done();
        }
        // prepareForAssignmentDeterminationLocked evaluates every live context, even when
        // enough idle contexts exist for the pending jobs. A fresh job that cannot use a
        // work-type slot simply stays pending if no running context is replaceable.
        let mut stoppable = false;
        for context in &active {
            stoppable |= self.should_stop_running_job(service, context)?.is_some();
        }
        let limit = self.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .steady_limit;
        for job in pending {
            if self.is_job_running(&job) {
                native_log_wtf::wtf_stack(native_log_wtf::SYSTEM, TAG,
                    "Pending queue contained a running job");
                service.remove_pending_after_start(&job);
                continue;
            }
            let work_types = self.job_work_types(&job)?;
            let work_type = self.work_count.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .can_job_start(work_types);
            let can_use_idle = self.active_contexts.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).len() < limit as usize;
            if work_type == WORK_TYPE_NONE || !can_use_idle
                || self.is_package_concurrency_limited(service, &job)? {
                let bias = job.runtime.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                    .ok_or(ServiceError::Order("JobStatus runtime before preemption bias"))?
                    .last_evaluated_bias;
                let higher_same_uid = active.iter().filter_map(|context| context.running_job())
                    .any(|running| running.key.calling_uid == job.key.calling_uid
                        && running.runtime.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                            .map_or(false, |runtime| runtime.last_evaluated_bias < bias));
                let requested_immediacy = job.info.fields().flags & ((1 << 4) | (1 << 5)) != 0;
                if stoppable || higher_same_uid || requested_immediacy {
                    return Err(ServiceError::Incomplete(
                        "JobConcurrencyManager running-context replacement assignment"));
                }
                continue;
            }
            let context = self.idle_contexts.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).pop()
                .ok_or(ServiceError::Order("JCM idle context before assignment"))?;
            self.work_count.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .stage_job(work_type, work_types);
            self.start_job(service, &context, &job, work_type)?;
            if context.running_job().is_none() {
                self.idle_contexts.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).push(context);
            }
        }
        self.note_concurrency(service, true);
        Ok(())
    }

    fn job_work_types(&self, job: &StoredJob) -> Result<i32, ServiceError> {
        if self._restrict_background_user {
            return Err(ServiceError::Incomplete(
                "JobConcurrencyManager foreground-user classification UserInfo"));
        }
        let runtime = job.runtime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let runtime = runtime.as_ref().ok_or(ServiceError::Order(
            "JobStatus runtime before work-type classification"))?;
        let fields = job.info.fields();
        let mut types = if runtime.last_evaluated_bias >= 40 { WORK_TYPE_TOP }
            else if runtime.last_evaluated_bias >= 30 { WORK_TYPE_FGS }
            else { WORK_TYPE_BG };
        if fields.flags & (1 << 4) != 0 && runtime.expedited_quota_approved
            && runtime.expedited_tare_approved { types |= WORK_TYPE_EJ; }
        else if fields.flags & (1 << 5) != 0
            && job.internal_flags & ((1 << 1) | (1 << 2)) == 0 { types |= WORK_TYPE_UI; }
        Ok(types)
    }

    fn treated_as_expedited(job: &StoredJob) -> Result<bool, ServiceError> {
        let runtime = job.runtime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let runtime = runtime.as_ref().ok_or(ServiceError::Order(
            "JobStatus runtime before JCM package count"))?;
        Ok(job.info.fields().flags & (1 << 4) != 0
            && runtime.expedited_quota_approved && runtime.expedited_tare_approved)
    }

    fn package_key(job: &StoredJob) -> Result<(i32, String), ServiceError> {
        Ok((job.source_user_id, job.source_package.clone().ok_or(ServiceError::Order(
            "JobStatus source package before JCM package count"))?))
    }

    fn is_package_concurrency_limited(&self, service: &JobSchedulerService,
        job: &StoredJob) -> Result<bool, ServiceError> {
        let bias = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before package limit"))?
            .last_evaluated_bias;
        if bias >= 40 { return Ok(false); }
        let max_total = self.work_count.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).max_total;
        if service.pending_queue_size() + self.running_jobs.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len() < max_total as usize {
            return Ok(false);
        }
        let key = Self::package_key(job)?;
        let expedited = Self::treated_as_expedited(job)?;
        let config = self.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (ej_limit, regular_limit) = (config.pkg_ej_limit, config.pkg_regular_limit);
        drop(config);
        let stats = self.active_package_stats.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(stats) = stats.get(&key) else { return Ok(false); };
        Ok(if expedited {
            stats.running_ej + stats.staged_ej >= ej_limit
        } else {
            stats.running_regular + stats.staged_regular >= regular_limit
        })
    }

    fn start_job(&self, service: &JobSchedulerService, worker: &Arc<JobServiceContext>,
        job: &StoredJob, work_type: i32) -> Result<(), ServiceError> {
        let key = Self::package_key(job)?;
        let expedited = Self::treated_as_expedited(job)?;
        self.active_package_stats.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(key.clone()).or_default().stage(expedited);
        let power = self.power.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or(ServiceError::Incomplete(
                "JobConcurrencyManager Context PowerManager"))?;
        let tag = job.wake_lock_tag().ok_or(ServiceError::Order(
            "JobStatus tag before temporary execution WakeLock"))?;
        let temporary = power.new_wake_lock(1, &tag).map_err(ServiceError::JobBinder)?;
        let source = service.derive_work_source(job.source_uid,
            job.source_package.as_deref())?;
        temporary.set_work_source(Some(&source)).map_err(ServiceError::JobBinder)?;
        temporary.set_reference_counted(false);
        temporary.acquire().map_err(ServiceError::JobBinder)?;
        // acquire is before the original try/finally. No controller or staging
        // compensation is added for an exception from the execution body.
        let result = (|| {
            let controllers = service.controllers_for_execution()?;
            for controller in &controllers {
                controller.prepare_for_execution(service, job)?;
            }
            self.active_package_stats.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry(key.clone()).or_default().unstage(expedited);
            let started = worker.execute_runnable_job(job, work_type)?;
            if started {
                self.running_jobs.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).push(job.clone());
                self.active_contexts.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).push(worker.clone());
                self.idle_contexts.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .retain(|idle| !Arc::ptr_eq(idle, worker));
                self.work_count.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).job_started(work_type);
                self.active_package_stats.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .entry(key.clone()).or_default().started(expedited);
                service.reset_pending_reason_cache(job);
            } else {
                native_framework::native_log_output::error_record(
                    native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Error executing {}", job.key.job_id));
                self.work_count.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .staged_job_failed(work_type);
                for controller in &controllers {
                    controller.unprepare_from_execution(job)?;
                }
            }
            service.remove_pending_after_start(job);
            Ok(())
        })();
        // Java finally's failure takes precedence over a failure from the try body.
        temporary.release().map_err(ServiceError::JobBinder)?;
        result
    }

    /// Called after JobSchedulerService's completion/requeue callback, while its one mLock is
    /// still held. The completed context is made idle before selecting a replacement.
    pub(crate) fn on_job_completed(&self, service: &JobSchedulerService,
        worker: &Arc<JobServiceContext>, job: &StoredJob, work_type: i32)
        -> Result<(), ServiceError> {
        self.work_count.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .job_finished(work_type);
        self.running_jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|running| !Arc::ptr_eq(&running.runtime, &job.runtime));
        self.active_contexts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|active| !Arc::ptr_eq(active, worker));
        if self.idle_contexts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .len() < 16 {
            self.idle_contexts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(worker.clone());
        }
        let key = Self::package_key(job)?;
        let expedited = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime after completion"))?
            .started_as_expedited_job;
        let mut packages = self.active_package_stats.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(stats) = packages.get_mut(&key) {
            stats.finished(expedited);
            if stats.idle() { packages.remove(&key); }
        } else {
            native_log_wtf::wtf_stack(native_log_wtf::SYSTEM, TAG,
                "Running job lacked active PackageStats");
        }
        drop(packages);
        if service.pending_queue_size() == 0 {
            worker.clear_preferred_uid();
            self.note_concurrency(service, false);
            return Ok(());
        }
        let config = self.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let at_limit = self.active_contexts.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len()
            >= config.steady_limit as usize;
        let max_wait_bypass = if config.max_wait_bypass {
            let now = elapsed_realtime();
            let shortest_remaining = self.active_contexts.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).iter()
                .map(|context| context.remaining_guaranteed_time_ms(now))
                .min().unwrap_or(i64::MAX);
            let counts = self.work_count.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let maximum_wait = if counts.pending_count(WORK_TYPE_UI) > 0 {
                config.max_wait_ui_ms
            } else if counts.pending_count(WORK_TYPE_EJ) > 0 {
                config.max_wait_ej_ms
            } else { config.max_wait_regular_ms };
            shortest_remaining >= maximum_wait
        } else { false };
        drop(config);
        if at_limit && !max_wait_bypass {
            worker.clear_preferred_uid();
            self.note_concurrency(service, false);
            return Ok(());
        }
        self.update_counter_config()?;
        let preferred_uid = worker.preferred_uid();
        let completed_bias = job.runtime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or(ServiceError::Order("completed JobStatus before preferred-UID selection"))?
            .last_evaluated_bias;
        let mut selected: Option<(StoredJob, i32, i32)> = None;
        let mut backup: Option<(StoredJob, i32, i32)> = None;
        for pending in service.pending_jobs_in_order() {
            if self.is_job_running(&pending) {
                native_log_wtf::wtf_stack(native_log_wtf::SYSTEM, TAG,
                    "Pending queue contained a running job");
                service.remove_pending_after_start(&pending);
                continue;
            }
            let bias = service.evaluate_job_bias(&pending);
            pending.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or(ServiceError::Order("JobStatus runtime before completion bias"))?
                .last_evaluated_bias = bias;
            if preferred_uid != -1 && pending.key.calling_uid != preferred_uid {
                if backup.is_none()
                    && !self.is_package_concurrency_limited(service, &pending)? {
                    let all = self.job_work_types(&pending)?;
                    let work = self.work_count.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).can_job_start(all);
                    if work != WORK_TYPE_NONE { backup = Some((pending, work, all)); }
                }
                continue;
            }
            if (preferred_uid == -1 || bias <= completed_bias)
                && self.is_package_concurrency_limited(service, &pending)? { continue; }
            if selected.as_ref().map_or(false, |(selected, _, _)| {
                selected.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().map_or(false, |runtime| runtime.last_evaluated_bias >= bias)
            }) { continue; }
            let all = self.job_work_types(&pending)?;
            let work = self.work_count.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).can_job_start(all);
            if work == WORK_TYPE_NONE && preferred_uid == -1 { continue; }
            selected = Some((pending,
                if work == WORK_TYPE_NONE { work_type } else { work }, all));
        }
        if preferred_uid != -1 && selected.is_none() {
            worker.clear_preferred_uid();
            selected = backup;
        }
        if let Some((job, work, all)) = selected {
            self.work_count.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .stage_job(work, all);
            self.start_job(service, worker, &job, work)?;
            if worker.running_job().is_some() {
                self.idle_contexts.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .retain(|idle| !Arc::ptr_eq(idle, worker));
            }
        }
        self.note_concurrency(service, false);
        Ok(())
    }

    fn note_concurrency(&self, service: &JobSchedulerService, histogram: bool) {
        let total = self.running_jobs.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len() as i32;
        let top = self.work_count.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).running[0];
        service.note_concurrency(total, top);
        if histogram {
            CONCURRENCY_HISTOGRAM.get().expect("initialized in constructor")
                .log_sample(self.active_contexts.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).len() as f32);
        }
    }

    pub(crate) fn new(context: &NativeApplicationContext, lock: Arc<Monitor>,
        activity_manager: &ActivityManagerInternal) -> Result<Arc<Self>, ServiceError> {
        // The class static initializer precedes all instance-constructor effects.
        let low_ram = is_low_ram_device_static().map_err(ServiceError::Dependency)?;
        // API-34's static initializer calls new MemInfoReader().getTotalSize() without
        // readMemInfo(). The fresh zero-filled reader therefore selects 16 on non-low-RAM.
        let ram_bytes = MemInfoReader::default().total_size();
        let default_limit = if low_ram { 8 } else if ram_bytes <= 6 * 1024_i64.pow(3) { 16 }
            else if ram_bytes <= 8 * 1024_i64.pow(3) { 20 }
            else if ram_bytes <= 12 * 1024_i64.pow(3) { 32 } else { 40 };
        WORK_CONFIGS.get_or_init(|| Mutex::new(default_work_configs(default_limit)));
        CONCURRENCY_HISTOGRAM.get_or_init(|| Histogram::new(
            "job_scheduler.value_hist_job_concurrency",
            UniformOptions::new(100, 0.0, 99.0)
                .expect("JobConcurrencyManager fixed Histogram bin options")));
        // Capture NMI in the original coordinator constructor, without requiring publication.
        // Non-UIJ jobs can also call setNotification; association state is not inferred from flags.
        let notification_coordinator = JobNotificationCoordinator::new();
        let handler = AppSchedulingModuleThread::get_handler()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?
            .ok_or(ServiceError::Incomplete("AppSchedulingModuleThread shared Handler"))?;
        // GracePeriodObserver evaluates these in constructor order, before the background-
        // user resource. A nullable UserManagerInternal is retained as nullable.
        let current_user = activity_manager.current_user_id();
        let user_manager = UserManagerInternal::get();
        let grace = context.context_integer(resource_ids::CONFIG_JOBSCHEDULERUSERGRACEPERIOD)
            .map_err(ServiceError::Dependency)?.max(0);
        let restrict = context.system_context_boolean(
            resource_ids::CONFIG_JOBSCHEDULERRESTRICTBACKGROUNDUSER)
            .map_err(ServiceError::Dependency)?;
        let dispatcher = Arc::new(RampDispatcher(Mutex::new(Weak::new())));
        let ramp_handler = handler.typed(dispatcher.clone());
        let owner = Arc::new(Self { lock, handler, ramp_handler,
            ramp_callback: CallbackToken::new(),
            service: Mutex::new(Weak::new()), power: Mutex::new(None),
            receiver: Mutex::new(None), observer: Mutex::new(None),
            notification_coordinator,
            _user_manager: user_manager,
            grace: Mutex::new(GracePeriodState {
                current_user, expiration: BTreeMap::new(),
            }),
            grace_period_ms: grace,
            _restrict_background_user: restrict,
            system_state: Mutex::new(SystemState { next_refresh_uptime: 0,
                last_trim_level: 0, selected_screen: 1, selected_trim: 0 }),
            default_steady_limit: default_limit,
            config: Mutex::new(ConcurrencyConfig::defaults(default_limit)),
            work_count: Mutex::new(WorkCountTracker::default()),
            idle_contexts: Mutex::new(Vec::new()),
            active_contexts: Mutex::new(Vec::new()),
            running_jobs: Mutex::new(Vec::new()),
            active_package_stats: Mutex::new(BTreeMap::new()),
            interactive: Mutex::new(InteractiveState { current: false, effective: false,
                last_screen_on_elapsed: 0, last_screen_off_elapsed: 0,
                screen_off_adjustment_delay_ms: 30_000 }),
        });
        *dispatcher.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Arc::downgrade(&owner);
        Ok(owner)
    }

    pub(crate) fn bind_service(&self, service: &Arc<JobSchedulerService>) {
        *self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Arc::downgrade(service);
    }

    /// refreshSystemStateLocked first advances its one-second throttle and resets to NORMAL.
    /// Only a checked RemoteException leaves that prefix in place and continues with NORMAL.
    fn update_counter_config(&self) -> Result<(), ServiceError> {
        let now = uptime_millis() as i64;
        {
            let mut state = self.system_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if now < state.next_refresh_uptime { return Ok(()); }
            state.next_refresh_uptime = now.wrapping_add(1_000);
            state.last_trim_level = 0;
        }
        let trim = match get_memory_trim_level() {
            Ok(trim) => trim,
            Err(error) if error.is_remote_transport_failure() => 0,
            Err(error) => return Err(ServiceError::ConcurrencyBinder(error)),
        };
        let screen = usize::from(!self.interactive.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).effective);
        let trim_index = match trim { 1 => 1, 2 => 2, 3 => 3, _ => 0 };
        let config = {
            let configs = WORK_CONFIGS.get().expect("initialized in constructor")
                .lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            configs[screen][trim_index].clone()
        };
        {
            let mut state = self.system_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.last_trim_level = trim;
            state.selected_screen = screen;
            state.selected_trim = trim_index;
        }
        self.work_count.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_config(config.max_total, config.min_reserved, config.absolute_max);
        Ok(())
    }

    /// Fetches the nullable BatteryStats Binder once, then creates the original default
    /// context count. A constructor failure keeps any contexts already inserted in the set.
    pub(crate) fn on_third_party_apps_can_start(self: &Arc<Self>,
        service: &Arc<JobSchedulerService>, tracker: &Arc<JobPackageTracker>)
        -> Result<(), ServiceError> {
        let battery_stats = native_framework::native_framework_service_manager::get_service("batterystats")
            .map_err(|error| ServiceError::Dependency(error.to_string()))?;
        let battery_stats = BatteryStatsServiceClient::as_interface(battery_stats)
            .map_err(|error| ServiceError::Dependency(error.to_string()))?;
        let limit = self.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .steady_limit;
        for _ in 0..limit {
            let context = JobServiceContext::new(service, self, tracker,
                battery_stats.clone())?;
            self.idle_contexts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(context);
        }
        Ok(())
    }

    /// The ConstantsObserver calls this once per changed concurrency prefix. Unlike the
    /// callback payload, the original updateConfigLocked takes a fresh full namespace snapshot.
    pub(crate) fn update_config(&self, device_config: &SystemServerDeviceConfig)
        -> Result<(), ServiceError> {
        let properties = device_config.read_properties("job_scheduler", &[])
            .map_err(ServiceError::Constants)?;
        let default_limit = self.default_steady_limit;
        let limit = properties.get_int("concurrency_limit", default_limit).min(64).max(8);
        self.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner).steady_limit = limit;
        self.interactive.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .screen_off_adjustment_delay_ms = properties.get_long(
                "concurrency_screen_off_adjustment_delay_ms", 30_000);
        {
            let mut configs = WORK_CONFIGS.get().expect("initialized in constructor")
                .lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for screen in configs.iter_mut() {
                for config in screen.iter_mut() { config.update(&properties, limit); }
            }
        }
        let mut config = self.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        config.pkg_ej_limit = properties.get_int("concurrency_pkg_concurrency_limit_ej", 3)
            .min(limit).max(1);
        config.pkg_regular_limit = properties.get_int(
            "concurrency_pkg_concurrency_limit_regular", default_limit / 2)
            .min(limit).max(1);
        config.max_wait_bypass = properties.get_boolean(
            "concurrency_enable_max_wait_time_bypass", true);
        config.max_wait_ui_ms = properties.get_long("concurrency_max_wait_ui_ms", 300_000)
            .max(0);
        config.max_wait_ej_ms = properties.get_long("concurrency_max_wait_ej_ms", 300_000)
            .max(config.max_wait_ui_ms);
        config.max_wait_regular_ms = properties.get_long(
            "concurrency_max_wait_regular_ms", 1_800_000)
            .max(config.max_wait_ej_ms);
        Ok(())
    }

    /// Original phase-500 order: obtain Context PowerManager, register the main-thread
    /// receiver, register the one GracePeriodObserver with AMS, then sample interactivity.
    pub(crate) fn on_system_ready(self: &Arc<Self>, context: &NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread) -> Result<(), ServiceError> {
        let power = context.power_manager().map_err(ServiceError::ConcurrencyBinder)?;
        *self.power.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = power.clone();
        let mut filter = IntentFilter::default();
        for action in [SCREEN_ON, SCREEN_OFF, DEVICE_IDLE_MODE_CHANGED,
            POWER_SAVE_MODE_CHANGED] { filter.add_action(action); }
        let object = NativeBroadcastReceiverObject::new(Box::new(PowerReceiver(self.clone())));
        let receiver = activity_thread.broadcast_receiver_in_context(context, &object, None)
            .map_err(ServiceError::Receiver)?;
        receiver.register_filter(ReceiverRegistrationSpec {
            filter, package_name: context.package_name(), feature_id: None,
            receiver_id: None, required_permission: None,
            user_id: context.user_id() as i32, flags: 0,
        }).map_err(ServiceError::Receiver)?;
        *self.receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(receiver);
        let observer = synchronous_observer(Arc::new(GraceObserver(self.clone())));
        let binder = observer.as_binder();
        match register_user_switch_observer(Some(&binder), Some(TAG)) {
            Ok(()) => *self.observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some(binder),
            Err(status) if status.local_exception().is_none()
                && status.is_remote_transport_failure() => {},
            Err(status) => return Err(ServiceError::ConcurrencyBinder(status)),
        }
        let power = power.ok_or(ServiceError::Incomplete(
            "JobConcurrencyManager Context PowerManager"))?;
        self.on_interactive_state_changed(power.is_interactive()
            .map_err(ServiceError::ConcurrencyBinder)?)
    }

    fn on_power_broadcast(&self, action: Option<&str>) -> Result<(), ServiceError> {
        match action {
            Some(SCREEN_ON) => self.on_interactive_state_changed(true),
            Some(SCREEN_OFF) => self.on_interactive_state_changed(false),
            Some(DEVICE_IDLE_MODE_CHANGED | POWER_SAVE_MODE_CHANGED) => {
                let power = self.power.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone().ok_or(ServiceError::Incomplete(
                        "JobConcurrencyManager Context PowerManager"))?;
                let is_doze = action == Some(DEVICE_IDLE_MODE_CHANGED);
                let should_stop = if is_doze {
                    power.is_device_idle_mode().map_err(ServiceError::ConcurrencyBinder)?
                } else { power.is_power_save_mode().map_err(ServiceError::ConcurrencyBinder)? };
                if should_stop {
                    let _lock = self.lock.enter();
                    let contexts = self.active_contexts.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                    if is_doze {
                        for context in &contexts {
                            let Some(job) = context.running_job() else { continue; };
                            let requested_ej = job.info.fields().flags & (1 << 4) != 0;
                            let exempt = job.runtime.lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .as_ref().ok_or(ServiceError::Order(
                                    "JobStatus runtime before doze stop"))?
                                .can_run_in_doze(requested_ej);
                            if !exempt { context.cancel_executing_job(4, 4,
                                Some("cancelled due to doze"))?; }
                        }
                    }
                    for context in contexts {
                        if context.running_job().is_some()
                            && context.remaining_guaranteed_time_ms(elapsed_realtime()) == 0 {
                            context.cancel_executing_job(4, 3,
                                Some(if is_doze { "deep doze" } else { "battery saver" }))?;
                        }
                    }
                }
                Ok(())
            },
            _ => Ok(()),
        }
    }

    fn on_interactive_state_changed(&self, interactive: bool) -> Result<(), ServiceError> {
        let _lock = self.lock.enter();
        let delay = {
            let mut state = self.interactive.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.current == interactive { return Ok(()); }
            state.current = interactive;
            let now = elapsed_realtime();
            if interactive {
                state.last_screen_on_elapsed = now;
                state.effective = true;
                None
            } else {
                state.last_screen_off_elapsed = now;
                Some(state.screen_off_adjustment_delay_ms.max(0) as u64)
            }
        };
        if let Some(delay) = delay {
            self.ramp_handler.send_delayed((), delay, MessageOptions {
                callback_token: Some(self.ramp_callback), ..Default::default()
            }).map_err(|error| ServiceError::Dispatch(error.to_string()))?;
        } else { self.handler.remove_callbacks(self.ramp_callback, None); }
        Ok(())
    }

    fn ramp_for_screen_off(&self) -> Result<(), ServiceError> {
        let _lock = self.lock.enter();
        let mut state = self.interactive.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.effective || state.last_screen_on_elapsed > state.last_screen_off_elapsed
            || state.last_screen_off_elapsed + state.screen_off_adjustment_delay_ms
                > elapsed_realtime() { return Ok(()); }
        state.effective = false;
        drop(state);
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or(ServiceError::Order(
                "JobConcurrencyManager service before screen-off ramp"))?;
        service.maybe_run_pending_jobs()
    }

    fn on_user_switch_complete(&self, new_user: i32) -> Result<(), ServiceError> {
        // GracePeriodObserver samples elapsed time before entering its private mLock. The
        // nullable LocalService was captured in its constructor, not looked up again here.
        let expiration = elapsed_realtime().wrapping_add(i64::from(self.grace_period_ms));
        let mut grace = self.grace.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if grace.current_user != -10_000 {
            let old_user = grace.current_user;
            let user_manager = self._user_manager.as_ref().ok_or(
                ServiceError::Incomplete("GracePeriodObserver constructor UserManagerInternal"))?;
            if user_manager.exists(old_user)
                .map_err(ServiceError::ConcurrencyBinder)? {
                grace.expiration.insert(old_user, expiration);
            }
        }
        grace.expiration.remove(&new_user);
        grace.current_user = new_user;
        Ok(())
    }
}
