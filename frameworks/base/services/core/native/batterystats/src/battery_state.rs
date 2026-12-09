// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[cfg(native_services_image)]
use native_framework::native_count_down_latch::CountDownLatch;
#[cfg(not(native_services_image))]
use native_count_down_latch_client::CountDownLatch;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_battery_stats_device_idle::constants::BatteryStatsConstants;
use crate::native_battery_stats_device_idle::external_stats::{
    EnergyConsumerConfig, EnergyConsumerDelta, PlatformIdleState, RailStats, RpmStats,
};
use crate::native_battery_stats_device_idle::kernel_stats::KernelWakelockReader;
use native_framework::native_kernel_memory_bandwidth_stats::KernelMemoryBandwidthStats;
use crate::native_battery_stats_device_idle::{
    lock, BinderCallStat, HistoryStepDetailsCalculatorImpl, UidBatteryCpuTimes, UidHistoryStepTimes,
};
use native_framework::native_battery_stats_history::{
    BatteryState, BatteryStatsHistory, Clock, Diagnostics, HistoryEventTracker, TraceDelegate,
};
use native_framework::native_battery_stats_level_step::{LevelStepError, LevelStepTracker};
use crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounter;
use native_framework::native_handler_runtime::{
    CallbackToken, Handler, HandlerThread, MessageOptions, TypedEventDispatcher,
    THREAD_PRIORITY_DEFAULT,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::error::Error;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

#[path = "screen.rs"]
mod screen;
#[path = "summary_v212.rs"]
mod summary_v212;
pub(in crate::native_battery_stats_device_idle) use summary_v212::ReadLockedOutcome;
#[path = "power_profile_state.rs"]
mod power_profile_state;
use power_profile_state::InstalledPowerProfile;

const UPDATE_ALL: u32 = 0x7f;
const UPDATE_CPU: u32 = 1 << 0;
const UPDATE_WIFI: u32 = 1 << 1;
const UPDATE_DISPLAY: u32 = 1 << 5;
const UPDATE_RADIO: u32 = 1 << 2;
const UPDATE_BT: u32 = 1 << 3;
const UPDATE_RPM: u32 = 1 << 4;
const UPDATE_ON_PROC_STATE_CHANGE: u32 = UPDATE_WIFI | UPDATE_RADIO | UPDATE_BT;
const POWER_BUCKET_CPU: usize = 3;
const POWER_BUCKET_SCREEN_ON: usize = 0;
const POWER_BUCKET_SCREEN_DOZE: usize = 1;
const POWER_BUCKET_SCREEN_OTHER: usize = 2;
const POWER_BUCKET_GNSS: usize = 6;
const POWER_BUCKET_CAMERA: usize = 8;
const POWER_DATA_UNAVAILABLE: i64 = -1;
const MAX_LEVEL_STEPS: usize = 200;
const EVENT_PROC: i32 = 0x0001;
const EVENT_JOB: i32 = 0x0006;
const EVENT_SYNC: i32 = 0x0004;
const EVENT_WAKE_LOCK: i32 = 0x0005;
const EVENT_FLAG_START: i32 = 0x8000;
const EVENT_FLAG_FINISH: i32 = 0x4000;
const EVENT_COUNT: i32 = 0x0016;
const STATE2_USB_DATA_LINK_FLAG: u32 = 1 << 18;
const WAKE_TYPE_PARTIAL: i32 = 0;
const WAKE_TYPE_FULL: i32 = 1;
const DELAY_UPDATE_WAKELOCKS_MS: i64 = 60_000;
extern "C" {
    fn native_battery_wakelock_state_changed(uid: i32, name: *const u8,
        name_length: usize, level: i32, state: i32, process_state: i32);
    fn native_battery_chained_wakelock_state_changed(uids: *const i32,
        tags: *const ChainedTag, count: usize, name: *const u8, name_length: usize,
        level: i32, state: i32, process_state: i32);
}
#[repr(C)]
struct ChainedTag { data: *const u8, length: usize }
pub type BatteryStatsResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct BinderCallKey {
    pub binder_class: String,
    pub transaction_code: i32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BinderCallAccounting {
    pub call_count: i64,
    pub recorded_call_count: i64,
    pub recorded_cpu_time_micros: i64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UidBinderCallAccounting {
    pub binder_call_count: i64,
    pub binder_call_stats: BTreeMap<BinderCallKey, BinderCallAccounting>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BatteryStateUpdate {
    pub status: i32,
    pub health: i32,
    pub plug_type: i32,
    pub level: i32,
    pub temperature_tenths_celsius: i32,
    pub voltage_millivolts: i32,
    pub charge_uah: i32,
    pub full_charge_uah: i32,
    pub charge_time_to_full_seconds: i64,
    pub elapsed_realtime_millis: i64,
    pub uptime_millis: i64,
    pub current_time_millis: i64,
}

pub trait BatteryStatsUserInfoProvider: Send + Sync {
    /// `None` is the original UserInfoProvider null snapshot before UMI publication:
    /// `exists(userId)` then accepts every user, rather than accepting none.
    fn user_ids(&self) -> BatteryStatsResult<Option<Vec<i32>>>;
}

pub struct BatteryStatsDependencies {
    pub system_dir: PathBuf,
    pub clock: Arc<dyn Clock>,
    pub diagnostics: Arc<dyn Diagnostics>,
    pub tracer: Option<Arc<dyn TraceDelegate>>,
    pub application_context: native_framework::native_context_impl::NativeApplicationContext,
    pub user_info: Arc<dyn BatteryStatsUserInfoProvider>,
    pub max_history_files: i32,
    pub max_history_buffer_size: i32,
    pub battery_level_collection_delay_millis: i64,
    pub low_ram: bool,
}

#[derive(Clone, Copy)]
pub(in crate::native_battery_stats_device_idle) enum CpuSyncKind {
    Wakelock,
    BatteryLevel,
    ProcessState(u32),
}

pub(in crate::native_battery_stats_device_idle) struct CpuSyncScheduler {
    owner: Mutex<Weak<super::Inner>>,
}

impl CpuSyncScheduler {
    pub(in crate::native_battery_stats_device_idle) fn new() -> Arc<Self> {
        Arc::new(Self { owner: Mutex::new(Weak::new()) })
    }
    pub(in crate::native_battery_stats_device_idle) fn publish(&self, owner: Weak<super::Inner>) {
        *lock(&self.owner) = owner;
    }
    fn owner(&self) -> Result<Arc<super::Inner>, native_framework::native_handler_runtime::CallbackFailure> {
        lock(&self.owner).upgrade().ok_or_else(||
            native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe, "BatteryStats original external worker is not bound")))
    }
    fn schedule(&self, kind: CpuSyncKind, delay_millis: i64) -> BatteryStatsResult<()> {
        let owner = self.owner().map_err(|error| Box::new(error) as Box<dyn Error + Send + Sync>)?;
        owner.external_stats.schedule_delayed(&owner, kind, delay_millis)
            .map(|_| ()).map_err(|error| Box::new(error) as Box<dyn Error + Send + Sync>)
    }
    fn cancel(&self, kind: CpuSyncKind)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        debug_assert!(matches!(kind, CpuSyncKind::Wakelock));
        self.owner()?.external_stats.cancel_wakelock()
    }
}

struct HistorySync {
    cpu: Arc<CpuSyncScheduler>,
    platform_idle: Arc<PlatformIdleState>,
}

impl crate::native_battery_stats_device_idle::HistoryStepExternalStatsSync for HistorySync {
    fn schedule_cpu_sync_due_to_wakelock_change(
        &self,
        delay_millis: i64,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        self.cpu
            .schedule(CpuSyncKind::Wakelock, delay_millis)
            .map_err(native_framework::native_battery_stats_history::Error::Dependency)
    }
}

pub(in crate::native_battery_stats_device_idle) struct BatteryStatsState {
    clock: Arc<dyn Clock>,
    diagnostics: Arc<dyn Diagnostics>,
    low_ram: bool,
    stats_file: PathBuf,
    daily_file: PathBuf,
    stats_write_lock: Mutex<()>,
    async_write_callback: Option<(Handler, CallbackToken)>,
    last_write_time_ms: i64,
    shutting_down: bool,
    // BatteryStatsImpl.mIgnoreNextExternalStats remains set from resetAllStatsLocked until
    // BatteryExternalStatsWorker completes one full collection.
    ignore_next_external_stats: bool,
    start_count: i32,
    uptime_us: i64,
    uptime_start_us: i64,
    realtime_us: i64,
    realtime_start_us: i64,
    start_clock_time_ms: i64,
    start_platform_version: Option<Vec<u16>>,
    end_platform_version: Option<Vec<u16>>,
    pub history: BatteryStatsHistory,
    pub calculator: HistoryStepDetailsCalculatorImpl,
    // Each original Uid is uniquely owned; BTree spare slots hold only pointers.
    pub uid_stats: BTreeMap<i32, Box<UidHistoryStepTimes>>,
    isolated_uids: BTreeMap<i32, i32>,
    isolated_uid_ref_counts: BTreeMap<i32, i32>,
    // Original mPendingRemovedUids queue, transient and independent of mIsolatedUids.
    pending_removed_uids: VecDeque<(i32, i64)>,
    cpu_time_in_freq_container: Option<native_framework::native_long_array_multi_state_counter::LongArrayContainer>,
    history_sync: HistorySync,
    active_events: HistoryEventTracker,
    wake_lock_nesting: i32,
    wake_lock_important: bool,
    // BatteryStatsImpl.mPartialTimers: live Uid.Wakelock main StopwatchTimers in start order.
    // Keys address the same UidCollections timers; no copy of timer accounting lives here.
    partial_timers: Vec<(i32, Vec<u16>)>,
    // Original independent mFullTimers pool, borrowing the same Uid.Wakelock FULL timers.
    full_timers: Vec<(i32, Vec<u16>)>,
    // BatteryStatsImpl.mRecordAllHistory is independent of record_usage_history and is false
    // until its original full-history control is invoked. That control is not yet migrated.
    record_all_history: bool,
    have_level: bool,
    on_battery: bool,
    charging: bool,
    power_save_mode_enabled: bool,
    cur_step_mode: i32,
    mod_step_mode: i32,
    last_wakeup_reason: Option<Vec<u16>>,
    last_wakeup_uptime_ms: i64,
    last_wakeup_elapsed_ms: i64,
    last_charge_step_level: i32,
    defer_set_charging: CallbackToken,
    mobile_radio_power_state: i32,
    on_battery_time_base: crate::native_battery_stats_device_idle::interactive::OnBatteryTimeBase,
    on_battery_screen_off_time_base: crate::native_battery_stats_device_idle::interactive::OnBatteryTimeBase,
    discharge_step_tracker: LevelStepTracker,
    charge_step_tracker: LevelStepTracker,
    daily_discharge_step_tracker: LevelStepTracker,
    daily_charge_step_tracker: LevelStepTracker,
    discharge_counter: LongSamplingCounter,
    discharge_screen_off_counter: LongSamplingCounter,
    discharge_screen_doze_counter: LongSamplingCounter,
    discharge_light_doze_counter: LongSamplingCounter,
    discharge_deep_doze_counter: LongSamplingCounter,
    interactive_timer: crate::native_battery_stats_device_idle::interactive::InteractiveTimer,
    #[allow(dead_code)] // Read/written at its fixed slots by the complete v212 summary.
    global_timer_summary: crate::native_battery_stats_device_idle::global_timer_summary::FixedGlobalTimerSummary,
    #[allow(dead_code)] // The complete v212 stream owns this optional per-RAT array.
    per_rat: [Option<crate::native_battery_stats_device_idle::radio_access_technology::RadioAccessTechnologyStats>;
        crate::native_battery_stats_device_idle::radio_access_technology::RAT_COUNT],
    #[allow(dead_code)] // Fixed mobile-radio/Wi-Fi timers around the controller activity slot.
    radio_wifi_summary: crate::native_battery_stats_device_idle::radio_wifi_summary::RadioWifiSummary,
    #[allow(dead_code)] // One ControllerActivityCounterImpl for each original global radio.
    wifi_activity: crate::native_battery_stats_device_idle::controller_activity_summary::ControllerActivityCounterSummary,
    #[allow(dead_code)]
    bluetooth_activity: crate::native_battery_stats_device_idle::controller_activity_summary::ControllerActivityCounterSummary,
    #[allow(dead_code)]
    modem_activity: crate::native_battery_stats_device_idle::controller_activity_summary::ControllerActivityCounterSummary,
    #[allow(dead_code)] // The fixed post-controller flags/timers of the complete v212 stream.
    global_tail_summary: crate::native_battery_stats_device_idle::global_tail_summary::GlobalTailSummary,
    screen: screen::ScreenStats,
    power_profile: Option<InstalledPowerProfile>,
    cpu_frequencies: crate::native_battery_stats_device_idle::uid_process_state::ImplCpuFrequencies,
    estimated_battery_capacity_mah: i32,
    last_learned_battery_capacity_uah: i32,
    min_learned_battery_capacity_uah: i32,
    max_learned_battery_capacity_uah: i32,
    discharge_unplug_level: i32,
    discharge_plug_level: i32,
    discharge_current_level: i32,
    low_discharge_amount_since_charge: i32,
    high_discharge_amount_since_charge: i32,
    discharge_screen_on_unplug_level: i32,
    discharge_screen_off_unplug_level: i32,
    discharge_screen_doze_unplug_level: i32,
    discharge_amount_screen_on: i32,
    discharge_amount_screen_off: i32,
    discharge_amount_screen_doze: i32,
    discharge_amount_screen_on_since_charge: i32,
    discharge_amount_screen_off_since_charge: i32,
    discharge_amount_screen_doze_since_charge: i32,
    external_screen_states: Vec<i32>,
    external_on_battery: Option<bool>,
    external_screen_off: Option<bool>,
    external_overall_state: Option<i32>,
    daily: crate::native_battery_stats_device_idle::daily::DailyStats,
    status: i32,
    health: i32,
    plug_type: i32,
    level: i32,
    temperature: i32,
    voltage: i32,
    charge_uah: i32,
    full_charge_uah: i32,
    charge_time_to_full_seconds: i64,
    battery_level_collection_delay_millis: i64,
    constants: BatteryStatsConstants,
    battery_plugged_in: bool,
    battery_plugged_in_realtime_millis: i64,
    usb_data_connected: Option<bool>,
    realtime_start_millis: i64,
    system_ready: bool,
    battery_reset_listener: Option<Arc<crate::native_battery_stats_device_idle::usage_stats_store::BatteryUsageStatsStore>>,
    no_auto_reset: bool,
    last_rpm_stats_update_time_millis: i64,
    rpm_timers: BTreeMap<Option<Vec<u16>>, SamplingTimer>,
    #[allow(dead_code)] // Complete v212 summary restores the separate screen-off RPM map.
    screen_off_rpm_timers: BTreeMap<Option<Vec<u16>>, SamplingTimer>,
    kernel_wakelock_reader: KernelWakelockReader,
    kernel_memory_bandwidth_reader: KernelMemoryBandwidthStats,
    kernel_wakelock_timers: BTreeMap<Option<Vec<u16>>, SamplingTimer>,
    wakeup_reason_timers: BTreeMap<Option<Vec<u16>>, SamplingTimer>,
    kernel_memory_timers: BTreeMap<i64, SamplingTimer>,
    rail_stats: RailStats,
    energy_config: Option<Arc<EnergyConsumerConfig>>,
    global_energy_consumer_stats: Option<native_framework::native_energy_consumer_stats::EnergyConsumerStats>,
    #[allow(dead_code)] // Final v212 slot after all Uid rows.
    binder_thread_cpu_times_us: Option<crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounterArray>,
}

impl BatteryStatsState {
    pub(in crate::native_battery_stats_device_idle) fn note_power_save_mode_locked_init(&mut self, enabled: bool,
        elapsed_ms: i64, uptime_ms: i64) -> BatteryStatsResult<()> {
        if enabled != self.power_save_mode_enabled {
            self.note_power_save_mode_locked(enabled, elapsed_ms, uptime_ms)
        } else {
            super::power_management::write_power_save_state(enabled);
            Ok(())
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn note_power_save_mode_locked(&mut self, enabled: bool,
        elapsed_ms: i64, uptime_ms: i64) -> BatteryStatsResult<()> {
        if enabled != self.power_save_mode_enabled {
            const STEP_LEVEL_MODE_POWER_SAVE: i32 = 0x04;
            let step = if enabled { STEP_LEVEL_MODE_POWER_SAVE } else { 0 };
            self.mod_step_mode |= (self.cur_step_mode & STEP_LEVEL_MODE_POWER_SAVE) ^ step;
            self.cur_step_mode = (self.cur_step_mode & !STEP_LEVEL_MODE_POWER_SAVE) | step;
            self.power_save_mode_enabled = enabled;
            let mut access = self.calculator.for_history(&mut self.uid_stats,
                &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
            if enabled {
                self.history.record_state2_start_event(elapsed_ms, uptime_ms,
                    1 << 31, &mut access)?;
            } else {
                self.history.record_state2_stop_event(elapsed_ms, uptime_ms,
                    1 << 31, &mut access)?;
            }
            self.global_timer_summary.note_power_save_mode(enabled, elapsed_ms,
                &self.on_battery_time_base);
            super::power_management::write_power_save_state(enabled);
        }
        Ok(())
    }

    fn aggregate_last_wakeup_uptime_locked(&mut self, _elapsed_ms: i64, uptime_ms: i64) {
        if let Some(reason) = &self.last_wakeup_reason {
            let duration_us = uptime_ms.wrapping_sub(self.last_wakeup_uptime_ms).wrapping_mul(1000);
            let timer = self.wakeup_reason_timers.entry(Some(reason.clone())).or_default();
            timer.set_time_base_running(self.on_battery_time_base.is_running());
            timer.update(timer.current_reported_time_us.wrapping_add(duration_us),
                timer.current_reported_count.wrapping_add(1));
            super::power_management::write_kernel_wakeup_reported(reason, duration_us,
                self.last_wakeup_elapsed_ms);
            self.last_wakeup_reason = None;
        }
        // elapsedRealtime is passed to the original SamplingTimer.add; this timer's
        // time-base observer already accounts the same edge, without an elapsed-time sample.
    }

    pub(in crate::native_battery_stats_device_idle) fn note_wakeup_reason_locked(&mut self, reason: Vec<u16>, elapsed_ms: i64,
        uptime_ms: i64) -> BatteryStatsResult<()> {
        self.aggregate_last_wakeup_uptime_locked(elapsed_ms, uptime_ms);
        let mut access = self.calculator.for_history(&mut self.uid_stats,
            &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
        self.history.record_wakeup_event(elapsed_ms, uptime_ms, &reason, &mut access)?;
        self.last_wakeup_reason = Some(reason);
        self.last_wakeup_uptime_ms = uptime_ms;
        self.last_wakeup_elapsed_ms = elapsed_ms;
        Ok(())
    }

    fn note_activity_usage_locked(&mut self, uid: i32, resumed: bool,
        elapsed_ms: i64, uptime_ms: i64) {
        let uid = self.map_uid(uid);
        let stats = self.uid_stats.entry(uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
        stats.summary.note_activity_usage(resumed, elapsed_ms, &self.on_battery_time_base);
    }

    fn note_process_anr_locked(&mut self, name: &str, uid: i32, elapsed_ms: i64, uptime_ms: i64) {
        let uid = self.map_uid(uid);
        if self.is_on_battery() {
            let process = self.uid_stats.entry(uid)
                .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)))
                .cpu.processes.entry(Some(name.to_utf16_vec())).or_default();
            process.anrs = process.anrs.wrapping_add(1);
        }
    }

    /// BatteryStatsImpl.noteProcessCrashLocked: Proc.incNumCrashesLocked while on battery.
    fn note_process_crash_locked(&mut self, name: &str, uid: i32, elapsed_ms: i64, uptime_ms: i64) {
        let uid = self.map_uid(uid);
        if self.is_on_battery() {
            let process = self.uid_stats.entry(uid)
                .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)))
                .cpu.processes.entry(Some(name.to_utf16_vec())).or_default();
            process.crashes = process.crashes.wrapping_add(1);
        }
    }

    fn add_foreground_time_locked(&mut self, uid: i32, package: &str,
        cpu_time_diff: i64, elapsed_ms: i64, uptime_ms: i64) {
        // getProcessStatsLocked maps the UID, creates the same Uid with the producer's
        // two clocks, then creates/updates its original process-name row. Proc's
        // foreground field does not have addCpuTimeLocked's TimeBase-running guard.
        let uid = self.map_uid(uid);
        let process = self.uid_stats.entry(uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)))
            .cpu.processes.entry(Some(package.to_utf16_vec())).or_default();
        process.foreground_time_ms = process.foreground_time_ms.wrapping_add(cpu_time_diff);
    }

    pub(in crate::native_battery_stats_device_idle) fn record_activity_manager_cpu_stats(
        &mut self,
        samples: &[super::ActivityManagerCpuSample],
        system_times: [i32; 6],
        process_record: &dyn Fn(i32, i32, i32) -> Option<(u32, String)>,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // BatteryStatsImpl.startAddingCpuStatsLocked cancels the pending wakelock CPU sync
        // even while plugged in. Its return value only gates the per-process loop.
        self.history_sync.cpu.cancel(CpuSyncKind::Wakelock)?;
        if self.on_battery {
            let mut total_user = 0_i32;
            let mut total_system = 0_i32;
            for sample in samples.iter().filter(|sample| sample.working) {
                total_user = total_user.wrapping_add(sample.user_ms);
                total_system = total_system.wrapping_add(sample.system_ms);
                let (uid, name) = process_record(sample.pid, sample.user_ms, sample.system_ms)
                    .unwrap_or((sample.uid as u32, sample.name.clone()));
                let uid = self.map_uid(uid as i32);
                let elapsed_ms = self.clock.elapsed_realtime_millis();
                let uptime_ms = self.clock.uptime_millis();
                let proc = self.uid_stats.entry(uid)
                    .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)))
                    .cpu.processes.entry(Some(name.to_utf16_vec())).or_default();
                if self.on_battery_time_base.is_running() {
                    proc.user_time_ms = proc.user_time_ms.wrapping_add(i64::from(sample.user_ms));
                    proc.system_time_ms = proc.system_time_ms.wrapping_add(i64::from(sample.system_ms));
                }
            }
            self.calculator.add_cpu_stats([total_user, total_system,
                system_times[0], system_times[1], system_times[2], system_times[3],
                system_times[4], system_times[5]]);
        }
        self.calculator.finish_adding_cpu_locked();
        Ok(())
    }
}

#[derive(Default)]
struct SamplingTimer {
    total_time_us: i64,
    time_before_mark_us: i64,
    total_count: i32,
    current_reported_time_us: i64,
    current_reported_count: i32,
    unplugged_reported_time_us: i64,
    unplugged_reported_count: i32,
    tracking: bool,
    time_base_running: bool,
    update_version: i32,
}

impl SamplingTimer {
    #[allow(dead_code)] // Used by the complete v212 global and per-UID timer map reader.
    fn read_summary(&mut self, input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel) {
        self.total_time_us = input.read_i64();
        self.total_count = input.read_i32();
        self.time_before_mark_us = self.total_time_us;
    }

    #[allow(dead_code)] // Used by the complete v212 global and per-UID timer map writer.
    fn write_summary(&self, output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel)
        -> native_framework::native_battery_stats_history::Result<()> {
        let reported_time = if self.time_base_running && self.tracking {
            self.current_reported_time_us.wrapping_sub(self.unplugged_reported_time_us)
        } else { 0 };
        let reported_count = if self.time_base_running && self.tracking {
            self.current_reported_count.wrapping_sub(self.unplugged_reported_count)
        } else { 0 };
        output.i64(self.total_time_us.wrapping_add(reported_time))?;
        output.i32(self.total_count.wrapping_add(reported_count))
    }

    fn set_time_base_running(&mut self, running: bool) {
        if self.time_base_running == running {
            return;
        }
        if running {
            if self.tracking {
                self.unplugged_reported_time_us = self.current_reported_time_us;
                self.unplugged_reported_count = self.current_reported_count;
            }
        } else if self.tracking {
            self.total_time_us = self.total_time_us.wrapping_add(
                self.current_reported_time_us
                    .wrapping_sub(self.unplugged_reported_time_us),
            );
            self.total_count = self.total_count.wrapping_add(
                self.current_reported_count
                    .wrapping_sub(self.unplugged_reported_count),
            );
        }
        self.time_base_running = running;
    }

    fn update(&mut self, reported_time_us: i64, reported_count: i32) {
        if reported_time_us < self.current_reported_time_us
            || reported_count < self.current_reported_count
        {
            if self.time_base_running && self.tracking {
                self.total_time_us = self.total_time_us.wrapping_add(
                    self.current_reported_time_us
                        .wrapping_sub(self.unplugged_reported_time_us),
                );
                self.total_count = self.total_count.wrapping_add(
                    self.current_reported_count
                        .wrapping_sub(self.unplugged_reported_count),
                );
            }
            self.current_reported_time_us = 0;
            self.current_reported_count = 0;
            self.unplugged_reported_time_us = 0;
            self.unplugged_reported_count = 0;
            self.tracking = false;
        }
        if self.time_base_running && !self.tracking {
            self.unplugged_reported_time_us = reported_time_us;
            self.unplugged_reported_count = reported_count;
        }
        self.tracking = true;
        self.current_reported_time_us = reported_time_us;
        self.current_reported_count = reported_count;
    }

    fn end_sample(&mut self) {
        if self.time_base_running && self.tracking {
            self.total_time_us = self.total_time_us.wrapping_add(
                self.current_reported_time_us
                    .wrapping_sub(self.unplugged_reported_time_us),
            );
            self.total_count = self.total_count.wrapping_add(
                self.current_reported_count
                    .wrapping_sub(self.unplugged_reported_count),
            );
        }
        self.current_reported_time_us = 0;
        self.current_reported_count = 0;
        self.unplugged_reported_time_us = 0;
        self.unplugged_reported_count = 0;
        self.tracking = false;
    }
}

fn read_named_timer_map(
    input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    map: &mut BTreeMap<Option<Vec<u16>>, SamplingTimer>,
    limit_name: &str,
) -> native_framework::native_battery_stats_history::Result<()> {
    let count = input.read_i32();
    if count > 10_000 {
        return Err(native_framework::native_battery_stats_history::Error::Format(format!(
            "File corrupt: too many {limit_name} {count}"
        )));
    }
    for _ in 0..count {
        if input.read_i32() != 0 {
            let name = input.read_string16()?;
            map.entry(name).or_default().read_summary(input);
        }
    }
    Ok(())
}

fn write_named_timer_map(
    output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    map: &BTreeMap<Option<Vec<u16>>, SamplingTimer>,
) -> native_framework::native_battery_stats_history::Result<()> {
    let count = i32::try_from(map.len()).map_err(|_| {
        native_framework::native_battery_stats_history::Error::Format(
            "BatteryStats timer map exceeds Parcel count range".to_owned())
    })?;
    output.i32(count)?;
    for (name, timer) in map {
        output.i32(1)?;
        output.string16(name.as_deref())?;
        timer.write_summary(output)?;
    }
    Ok(())
}

impl BatteryStatsState {
    pub(in crate::native_battery_stats_device_idle) fn new(
        dependencies: &BatteryStatsDependencies,
        cpu_sync: Arc<CpuSyncScheduler>,
        platform_idle: Arc<PlatformIdleState>,
    ) -> Result<Self, crate::native_battery_stats_device_idle::BatteryStatsConstructionError> {
        let mut calculator = HistoryStepDetailsCalculatorImpl::default();
        let mut initial_calculator = InitialStepCalculator(&mut calculator);
        let history = BatteryStatsHistory::new(
            &dependencies.system_dir,
            dependencies.max_history_files,
            dependencies.max_history_buffer_size,
            dependencies.clock.clone(),
            dependencies.diagnostics.clone(),
            dependencies.tracer.clone(),
            &mut initial_calculator,
        )
        .map_err(|error| format!("BatteryStats history construction failed: {error}"))?;
        // BatteryStatsImpl.initTimes samples uptime then elapsed realtime after History and
        // timers exist; both TimeBases retain these same initial clock values.
        let uptime_us = dependencies.clock.uptime_millis().wrapping_mul(1000);
        let realtime_us = dependencies.clock.elapsed_realtime_millis().wrapping_mul(1000);
        let start_clock_time_ms = dependencies.clock.current_time_millis();
        let mut on_battery_time_base = crate::native_battery_stats_device_idle::interactive::OnBatteryTimeBase::default();
        on_battery_time_base.init(uptime_us, realtime_us);
        let mut on_battery_screen_off_time_base = crate::native_battery_stats_device_idle::interactive::OnBatteryTimeBase::default();
        on_battery_screen_off_time_base.init(uptime_us, realtime_us);
        // BatteryStatsImpl constructor snapshots the process-shared Build.ID after initTimes.
        let build_id = native_framework::native_build_time::id()
            .map_err(|error| format!("BatteryStats Build.ID initialization failed: {error}"))?;
        let platform_version = Some(build_id.to_utf16_vec());
        Ok(Self {
            clock: Arc::clone(&dependencies.clock),
            diagnostics: Arc::clone(&dependencies.diagnostics),
            low_ram: dependencies.low_ram,
            stats_file: dependencies.system_dir.join("batterystats.bin"),
            daily_file: dependencies.system_dir.join("batterystats-daily.xml"),
            stats_write_lock: Mutex::new(()),
            async_write_callback: None,
            last_write_time_ms: 0,
            shutting_down: false,
            ignore_next_external_stats: false,
            start_count: 1,
            uptime_us: 0,
            uptime_start_us: uptime_us,
            realtime_us: 0,
            realtime_start_us: realtime_us,
            start_clock_time_ms,
            start_platform_version: platform_version.clone(),
            end_platform_version: platform_version,
            history,
            calculator,
            uid_stats: BTreeMap::new(),
            isolated_uids: BTreeMap::new(),
            isolated_uid_ref_counts: BTreeMap::new(),
            pending_removed_uids: VecDeque::new(),
            cpu_time_in_freq_container: None,
            history_sync: HistorySync {
                cpu: cpu_sync,
                platform_idle,
            },
            active_events: HistoryEventTracker::default(),
            wake_lock_nesting: 0,
            wake_lock_important: false,
            partial_timers: Vec::new(),
            full_timers: Vec::new(),
            record_all_history: false,
            have_level: false,
            on_battery: false,
            charging: true,
            power_save_mode_enabled: false,
            cur_step_mode: 0,
            mod_step_mode: 0,
            last_wakeup_reason: None,
            last_wakeup_uptime_ms: 0,
            last_wakeup_elapsed_ms: 0,
            last_charge_step_level: 0,
            defer_set_charging: CallbackToken::new(),
            // BatteryStatsImpl starts at DataConnectionRealTimeInfo.DC_POWER_STATE_LOW.
            mobile_radio_power_state: 1,
            on_battery_time_base,
            on_battery_screen_off_time_base,
            discharge_step_tracker: LevelStepTracker::new(MAX_LEVEL_STEPS),
            charge_step_tracker: LevelStepTracker::new(MAX_LEVEL_STEPS),
            daily_discharge_step_tracker: LevelStepTracker::new(MAX_LEVEL_STEPS * 2),
            daily_charge_step_tracker: LevelStepTracker::new(MAX_LEVEL_STEPS * 2),
            discharge_counter: LongSamplingCounter::default(),
            discharge_screen_off_counter: LongSamplingCounter::default(),
            discharge_screen_doze_counter: LongSamplingCounter::default(),
            discharge_light_doze_counter: LongSamplingCounter::default(),
            discharge_deep_doze_counter: LongSamplingCounter::default(),
            interactive_timer: crate::native_battery_stats_device_idle::interactive::InteractiveTimer::default(),
            global_timer_summary: crate::native_battery_stats_device_idle::global_timer_summary::FixedGlobalTimerSummary::default(),
            per_rat: std::array::from_fn(|_| None),
            radio_wifi_summary: crate::native_battery_stats_device_idle::radio_wifi_summary::RadioWifiSummary::default(),
            wifi_activity: crate::native_battery_stats_device_idle::controller_activity_summary::ControllerActivityCounterSummary::new(1),
            bluetooth_activity: crate::native_battery_stats_device_idle::controller_activity_summary::ControllerActivityCounterSummary::new(1),
            modem_activity: crate::native_battery_stats_device_idle::controller_activity_summary::ControllerActivityCounterSummary::new(5),
            global_tail_summary: crate::native_battery_stats_device_idle::global_tail_summary::GlobalTailSummary::default(),
            screen: screen::ScreenStats::new(),
            power_profile: None,
            cpu_frequencies: crate::native_battery_stats_device_idle::uid_process_state::ImplCpuFrequencies::default(),
            estimated_battery_capacity_mah: -1,
            last_learned_battery_capacity_uah: 0,
            min_learned_battery_capacity_uah: 0,
            max_learned_battery_capacity_uah: 0,
            discharge_unplug_level: 0,
            discharge_plug_level: -1,
            discharge_current_level: 0,
            low_discharge_amount_since_charge: 0,
            high_discharge_amount_since_charge: 0,
            discharge_screen_on_unplug_level: 0,
            discharge_screen_off_unplug_level: 0,
            discharge_screen_doze_unplug_level: 0,
            discharge_amount_screen_on: 0,
            discharge_amount_screen_off: 0,
            discharge_amount_screen_doze: 0,
            discharge_amount_screen_on_since_charge: 0,
            discharge_amount_screen_off_since_charge: 0,
            discharge_amount_screen_doze_since_charge: 0,
            external_screen_states: vec![0],
            external_on_battery: None,
            external_screen_off: None,
            external_overall_state: None,
            daily: crate::native_battery_stats_device_idle::daily::DailyStats::new(&dependencies.clock)
                .map_err(|error| format!("BatteryStats daily deadline construction failed: {error}"))?,
            status: 0,
            health: 0,
            plug_type: 0,
            level: 0,
            temperature: 0,
            voltage: 0,
            charge_uah: 0,
            full_charge_uah: 0,
            charge_time_to_full_seconds: -1,
            battery_level_collection_delay_millis: dependencies
                .battery_level_collection_delay_millis,
            constants: BatteryStatsConstants::new(dependencies.low_ram),
            battery_plugged_in: false,
            battery_plugged_in_realtime_millis: 0,
            usb_data_connected: None,
            realtime_start_millis: realtime_us / 1000,
            system_ready: false,
            battery_reset_listener: None,
            no_auto_reset: false,
            last_rpm_stats_update_time_millis: -1_000,
            rpm_timers: BTreeMap::new(),
            screen_off_rpm_timers: BTreeMap::new(),
            kernel_wakelock_reader: KernelWakelockReader::new()?,
            kernel_memory_bandwidth_reader: KernelMemoryBandwidthStats::new()?,
            kernel_wakelock_timers: BTreeMap::new(),
            wakeup_reason_timers: BTreeMap::new(),
            kernel_memory_timers: BTreeMap::new(),
            rail_stats: RailStats::new(),
            energy_config: None,
            global_energy_consumer_stats: None,
            binder_thread_cpu_times_us: None,
        })
    }

    pub(in crate::native_battery_stats_device_idle) fn battery_voltage_mv(&self) -> i32 {
        if self.have_level {
            self.voltage
        } else {
            POWER_DATA_UNAVAILABLE as i32
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn configure_daily_writer(&mut self, background_handler: Option<&Handler>) {
        self.daily.configure_writer(background_handler, self.daily_file.clone(),
            Arc::clone(&self.diagnostics));
    }

    pub(in crate::native_battery_stats_device_idle) fn configure_async_write(&mut self, handler: Option<&Handler>, token: CallbackToken) {
        self.async_write_callback = handler.cloned().map(|handler| (handler, token));
    }

    pub(in crate::native_battery_stats_device_idle) fn prepare_async_write(&self) -> MessageOptions {
        let Some((handler, token)) = &self.async_write_callback else {
            return MessageOptions::default();
        };
        handler.remove_callbacks(*token, None);
        MessageOptions { callback_token: Some(*token), ..MessageOptions::default() }
    }

    #[allow(dead_code)] // Full v212 reader invokes this after VERSION and History, under Impl.
    pub(in crate::native_battery_stats_device_idle) fn read_summary_header(
        &mut self,
        input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        self.start_count = input.read_i32();
        self.uptime_us = input.read_i64();
        self.realtime_us = input.read_i64();
        self.start_clock_time_ms = input.read_i64();
        self.start_platform_version = input.read_string16()?;
        self.end_platform_version = input.read_string16()?;
        self.on_battery_time_base.read_summary(input);
        self.on_battery_screen_off_time_base.read_summary(input);
        Ok(())
    }

    #[allow(dead_code)] // Full v212 writer calls getStartClockTime first, then samples clocks.
    pub(in crate::native_battery_stats_device_idle) fn write_summary_header(
        &self,
        output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
        now_uptime_us: i64,
        now_realtime_us: i64,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        output.i32(self.start_count)?;
        output.i64(self.uptime_us.wrapping_add(
            now_uptime_us.wrapping_sub(self.uptime_start_us)))?;
        output.i64(self.realtime_us.wrapping_add(
            now_realtime_us.wrapping_sub(self.realtime_start_us)))?;
        output.i64(self.start_clock_time_ms)?;
        output.string16(self.start_platform_version.as_deref())?;
        output.string16(self.end_platform_version.as_deref())?;
        self.on_battery_time_base.write_summary(output, now_uptime_us, now_realtime_us)?;
        self.on_battery_screen_off_time_base.write_summary(output, now_uptime_us, now_realtime_us)
    }

    #[allow(dead_code)] // Original readSummary increments only after EnergyConsumerStats.
    pub(in crate::native_battery_stats_device_idle) fn advance_start_count_after_energy_summary(&mut self) {
        self.start_count = self.start_count.wrapping_add(1);
    }

    #[allow(dead_code)] // Original readLocked replaces end version after History.readSummary.
    pub(in crate::native_battery_stats_device_idle) fn finish_summary_restore_platform_version(&mut self) -> Result<(), String> {
        let build_id = native_framework::native_build_time::id()
            .map_err(|error| format!("BatteryStats Build.ID restore failed: {error}"))?;
        self.end_platform_version = Some(build_id.to_utf16_vec());
        Ok(())
    }

    #[allow(dead_code)] // Full v212 reader calls this after both TimeBase summaries.
    pub(in crate::native_battery_stats_device_idle) fn read_discharge_scalar_summary(
        &mut self,
        input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) {
        self.discharge_unplug_level = input.read_i32();
        self.discharge_plug_level = input.read_i32();
        self.discharge_current_level = input.read_i32();
        self.level = input.read_i32();
        self.estimated_battery_capacity_mah = input.read_i32();
        self.last_learned_battery_capacity_uah = input.read_i32();
        self.min_learned_battery_capacity_uah = input.read_i32();
        self.max_learned_battery_capacity_uah = input.read_i32();
        self.low_discharge_amount_since_charge = input.read_i32();
        self.high_discharge_amount_since_charge = input.read_i32();
        self.discharge_amount_screen_on_since_charge = input.read_i32();
        self.discharge_amount_screen_off_since_charge = input.read_i32();
        self.discharge_amount_screen_doze_since_charge = input.read_i32();
    }

    #[allow(dead_code)] // Full v212 writer calls the original live discharge getters here.
    pub(in crate::native_battery_stats_device_idle) fn write_discharge_scalar_summary(
        &self,
        output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        let mut low = self.low_discharge_amount_since_charge;
        let mut high = self.high_discharge_amount_since_charge;
        if self.on_battery && self.discharge_current_level < self.discharge_unplug_level {
            low = low.wrapping_add(self.discharge_unplug_level
                .wrapping_sub(self.discharge_current_level).wrapping_sub(1));
            high = high.wrapping_add(self.discharge_unplug_level
                .wrapping_sub(self.discharge_current_level));
        }
        let screen_state = self.screen.state();
        let mut on = self.discharge_amount_screen_on_since_charge;
        let mut off = self.discharge_amount_screen_off_since_charge;
        let mut doze = self.discharge_amount_screen_doze_since_charge;
        if self.on_battery {
            if matches!(screen_state, 2 | 5 | 6)
                && self.discharge_current_level < self.discharge_screen_on_unplug_level {
                on = on.wrapping_add(self.discharge_screen_on_unplug_level
                    .wrapping_sub(self.discharge_current_level));
            }
            if screen_state == 1 && self.discharge_current_level < self.discharge_screen_off_unplug_level {
                off = off.wrapping_add(self.discharge_screen_off_unplug_level
                    .wrapping_sub(self.discharge_current_level));
            }
            if matches!(screen_state, 3 | 4)
                && self.discharge_current_level < self.discharge_screen_doze_unplug_level {
                doze = doze.wrapping_add(self.discharge_screen_doze_unplug_level
                    .wrapping_sub(self.discharge_current_level));
            }
        }
        // getDischargeAmountScreenOffSinceCharge includes the doze getter for compatibility.
        off = off.wrapping_add(doze);
        for value in [self.discharge_unplug_level, self.discharge_plug_level,
            self.discharge_current_level, self.level, self.estimated_battery_capacity_mah,
            self.last_learned_battery_capacity_uah, self.min_learned_battery_capacity_uah,
            self.max_learned_battery_capacity_uah, low, high, on, off, doze] {
            output.i32(value)?;
        }
        Ok(())
    }

    // These are called from the full v212 summary reader/writer after the preceding scalars.
    #[allow(dead_code)]
    pub(in crate::native_battery_stats_device_idle) fn read_level_step_summary(
        &mut self,
        input: &mut crate::native_battery_stats_device_idle::summary::SummaryParcel<'_>,
    ) -> Result<(), LevelStepError> {
        crate::native_battery_stats_device_idle::summary::read_level_step_trackers(input,
            &mut self.discharge_step_tracker, &mut self.charge_step_tracker,
            &mut self.daily_discharge_step_tracker, &mut self.daily_charge_step_tracker)
    }

    #[allow(dead_code)]
    pub(in crate::native_battery_stats_device_idle) fn write_level_step_summary(
        &self,
        output: &mut crate::native_battery_stats_device_idle::summary::SummaryParcel<'_>,
    ) -> Result<(), LevelStepError> {
        crate::native_battery_stats_device_idle::summary::write_level_step_trackers(output,
            &self.discharge_step_tracker, &self.charge_step_tracker,
            &self.daily_discharge_step_tracker, &self.daily_charge_step_tracker)
    }

    #[allow(dead_code)]
    pub(in crate::native_battery_stats_device_idle) fn read_discharge_counter_summary(
        &mut self,
        input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) {
        self.discharge_counter.read_summary(input);
        self.discharge_screen_off_counter.read_summary(input);
        self.discharge_screen_doze_counter.read_summary(input);
        self.discharge_light_doze_counter.read_summary(input);
        self.discharge_deep_doze_counter.read_summary(input);
    }

    #[allow(dead_code)]
    pub(in crate::native_battery_stats_device_idle) fn write_discharge_counter_summary(
        &self,
        output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        self.discharge_counter.write_summary(output)?;
        self.discharge_screen_off_counter.write_summary(output)?;
        self.discharge_screen_doze_counter.write_summary(output)?;
        self.discharge_light_doze_counter.write_summary(output)?;
        self.discharge_deep_doze_counter.write_summary(output)
    }

    #[allow(dead_code)] // Complete reader calls this after the interactive timer.
    pub(in crate::native_battery_stats_device_idle) fn read_fixed_global_timer_summary(
        &mut self,
        input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) {
        self.global_timer_summary.read(input);
    }

    #[allow(dead_code)] // Complete writer calls this before the optional per-RAT array.
    pub(in crate::native_battery_stats_device_idle) fn write_fixed_global_timer_summary(
        &self,
        output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
        now_realtime_us: i64,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        self.global_timer_summary.write(output, now_realtime_us, &self.on_battery_time_base)
    }

    #[allow(dead_code)] // Full v212 reader calls this directly after fixed global counters.
    pub(in crate::native_battery_stats_device_idle) fn read_rat_summary(
        &mut self,
        input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        let count = input.read_i32();
        for rat in 0..count {
            if input.read_i32() == 0 {
                continue;
            }
            let slot = self.per_rat.get_mut(rat as usize).ok_or_else(||
                native_framework::native_battery_stats_history::Error::Format(format!(
                    "BatteryStats RAT index {rat} is out of range"
                )))?;
            slot.get_or_insert_with(||
                crate::native_battery_stats_device_idle::radio_access_technology::RadioAccessTechnologyStats::new(rat as usize))
                .read(input)?;
        }
        Ok(())
    }

    #[allow(dead_code)] // Full v212 writer calls this before mobile-radio timers.
    pub(in crate::native_battery_stats_device_idle) fn write_rat_summary(
        &self,
        output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
        now_realtime_us: i64,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        output.i32(self.per_rat.len() as i32)?;
        for slot in &self.per_rat {
            if let Some(rat) = slot {
                output.i32(1)?;
                rat.write(output, now_realtime_us, &self.on_battery_time_base)?;
            } else {
                output.i32(0)?;
            }
        }
        Ok(())
    }

    #[allow(dead_code)] // Complete v212 reader calls this between RAT and Wi-Fi activity.
    pub(in crate::native_battery_stats_device_idle) fn read_radio_wifi_before_activity(
        &mut self,
        input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) {
        self.mobile_radio_power_state = 1; // DC_POWER_STATE_LOW in DataConnectionRealTimeInfo.
        self.radio_wifi_summary.read_before_wifi_activity(input);
    }

    #[allow(dead_code)] // Complete v212 writer calls this at the same fixed stream slot.
    pub(in crate::native_battery_stats_device_idle) fn write_radio_wifi_before_activity(
        &self,
        output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
        now_realtime_us: i64,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        self.radio_wifi_summary.write_before_wifi_activity(
            output, now_realtime_us, &self.on_battery_time_base)
    }

    #[allow(dead_code)] // Complete v212 reader calls this after the Wi-Fi active timer.
    pub(in crate::native_battery_stats_device_idle) fn read_wifi_activity_summary(
        &mut self,
        input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        self.wifi_activity.read(input, self.on_battery_time_base.is_running(), self.clock.as_ref())
    }

    #[allow(dead_code)] // Complete v212 writer calls this before GPS quality timers.
    pub(in crate::native_battery_stats_device_idle) fn write_wifi_activity_summary(
        &self,
        output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        self.wifi_activity.write(output)
    }

    #[allow(dead_code)] // Original reader visits GPS quality immediately after Wi-Fi activity.
    pub(in crate::native_battery_stats_device_idle) fn read_gps_quality_summary(
        &mut self,
        input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) {
        self.radio_wifi_summary.read_gps_quality(input);
    }

    #[allow(dead_code)] // Original writer uses the same slot before Bluetooth activity.
    pub(in crate::native_battery_stats_device_idle) fn write_gps_quality_summary(
        &self,
        output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
        now_realtime_us: i64,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        self.radio_wifi_summary.write_gps_quality(
            output, now_realtime_us, &self.on_battery_time_base)
    }

    #[allow(dead_code)] // Complete v212 reader calls this after GPS quality timers.
    pub(in crate::native_battery_stats_device_idle) fn read_bluetooth_modem_activity_summary(
        &mut self,
        input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        let running = self.on_battery_time_base.is_running();
        self.bluetooth_activity.read(input, running, self.clock.as_ref())?;
        self.modem_activity.read(input, running, self.clock.as_ref())
    }

    #[allow(dead_code)] // Complete v212 writer calls this before reporting flags.
    pub(in crate::native_battery_stats_device_idle) fn write_bluetooth_modem_activity_summary(
        &self,
        output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        self.bluetooth_activity.write(output)?;
        self.modem_activity.write(output)
    }

    #[allow(dead_code)] // Full v212 reader calls this before variable global timer maps.
    pub(in crate::native_battery_stats_device_idle) fn read_global_tail_summary(
        &mut self,
        input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) {
        self.global_tail_summary.read(input);
    }

    #[allow(dead_code)] // Full v212 writer calls this at the matching original stream slot.
    pub(in crate::native_battery_stats_device_idle) fn write_global_tail_summary(
        &self,
        output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
        now_realtime_us: i64,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        self.global_tail_summary.write(output, now_realtime_us, &self.on_battery_time_base)
    }

    #[allow(dead_code)] // Full v212 reader visits these five maps before the UID count.
    pub(in crate::native_battery_stats_device_idle) fn read_global_timer_maps(
        &mut self,
        input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        read_named_timer_map(input, &mut self.rpm_timers, "rpm stats")?;
        read_named_timer_map(input, &mut self.screen_off_rpm_timers, "screen-off rpm stats")?;
        read_named_timer_map(input, &mut self.kernel_wakelock_timers,
            "kernel wake locks")?;
        read_named_timer_map(input, &mut self.wakeup_reason_timers, "wakeup reasons")?;
        let count = input.read_i32();
        for _ in 0..count {
            if input.read_i32() != 0 {
                let name = input.read_i64();
                self.kernel_memory_timers.entry(name).or_default().read_summary(input);
            }
        }
        Ok(())
    }

    #[allow(dead_code)] // Full v212 writer emits these maps before the UID count.
    pub(in crate::native_battery_stats_device_idle) fn write_global_timer_maps(
        &self,
        output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        write_named_timer_map(output, &self.rpm_timers)?;
        write_named_timer_map(output, &self.screen_off_rpm_timers)?;
        write_named_timer_map(output, &self.kernel_wakelock_timers)?;
        write_named_timer_map(output, &self.wakeup_reason_timers)?;
        let count = i32::try_from(self.kernel_memory_timers.len()).map_err(|_| {
            native_framework::native_battery_stats_history::Error::Format(
                "BatteryStats kernel memory timer map exceeds Parcel count range".to_owned())
        })?;
        output.i32(count)?;
        for (name, timer) in &self.kernel_memory_timers {
            output.i32(1)?;
            output.i64(*name)?;
            timer.write_summary(output)?;
        }
        Ok(())
    }

    #[allow(dead_code)] // The last fixed slot in the complete v212 reader.
    pub(in crate::native_battery_stats_device_idle) fn read_binder_thread_cpu_summary(
        &mut self,
        input: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        self.binder_thread_cpu_times_us =
            crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounterArray::read_nullable(input)?;
        Ok(())
    }

    #[allow(dead_code)] // The last fixed slot in the complete v212 writer.
    pub(in crate::native_battery_stats_device_idle) fn write_binder_thread_cpu_summary(
        &self,
        output: &mut native_framework::native_battery_stats_history::BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounterArray::write_nullable(
            output, self.binder_thread_cpu_times_us.as_ref())
    }

    /// BatteryStatsImpl.writeSyncLocked removes the one pending mWriteAsyncRunnable. The
    /// caller retains the Impl monitor across summary AtomicFile and then History I/O.
    pub(in crate::native_battery_stats_device_idle) fn write_sync_locked(&mut self) -> Result<(), String> {
        let (handler, callback) = self.async_write_callback.as_ref().ok_or_else(||
            "BatteryStats BackgroundThread Handler is not published".to_owned())?;
        handler.remove_callbacks(*callback, None);
        self.write_stats_atomic_locked()?;
        if !self.shutting_down {
            self.history.write_history().map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn note_interactive(&mut self, interactive: bool, elapsed_ms: i64) {
        self.interactive_timer.note(interactive, elapsed_ms, &self.on_battery_time_base);
    }

    fn map_uid(&self, uid: i32) -> i32 {
        if native_framework::native_process_uid::is_sdk_sandbox_uid(uid) {
            native_framework::native_process_uid::get_app_uid_for_sdk_sandbox_uid(uid)
        } else { self.isolated_uids.get(&uid).copied().unwrap_or(uid) }
    }

    fn note_user_activity(&mut self, uid: i32, event: i32, elapsed_ms: i64, uptime_ms: i64) {
        if !self.on_battery {
            return;
        }
        let uid = self.map_uid(uid);
        self.uid_stats.entry(uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)))
            .summary.note_user_activity(event, &self.on_battery_time_base);
    }

    /// BatteryStatsImpl.noteUidProcessStateLocked on the same retained Uid. The original
    /// service Handler has already updated CpuWakeupStats and now holds the Impl monitor.
    fn note_uid_process_state_locked(
        &mut self,
        uid: i32,
        am_state: i32,
        elapsed_ms: i64,
        uptime_ms: i64,
        cpu: &mut crate::native_battery_stats_device_idle::external_stats::CpuStatsCollector,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let parent_uid = self.map_uid(uid);
        if uid != parent_uid && !native_framework::native_process_uid::is_sdk_sandbox_uid(uid) {
            // An isolated UID's state is already rolled into its parent by AMS.
            return Ok(());
        }
        crate::native_battery_stats_device_idle::uid_process_state::log_process_state_changed(uid, am_state);
        let next = crate::native_battery_stats_device_idle::uid_process_state::internal_process_state(am_state);
        // Original getUidStatsLocked runs BEFORE updateUidProcessStateLocked's early return.
        // Even a first NOT_EXISTENT event creates the Uid, but does not start a timer,
        // sample CPU counters or schedule a sync when its constructor state is unchanged.
        let (previous, foreground_service) = {
            let stats = self.uid_stats.entry(parent_uid)
                .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
            let process = stats.process_state.as_ref().ok_or_else(||
                BatteryStatsCallbackError(format!(
                    "BatteryStats UID {parent_uid} lacks its constructor process-state state"))
                    .into_callback_failure())?;
            (process.state, process.foreground_service)
        };
        let user_aware_service = am_state == 4;
        if previous == next && foreground_service == user_aware_service { return Ok(()); }
        let profile = self.power_profile.as_ref().map(|installed| installed.profile.as_ref());
        let clock = Arc::clone(&self.clock);
        let stats = self.uid_stats.get_mut(&parent_uid)
            .expect("original getUidStatsLocked inserted the same Uid above");
        let process = stats.process_state.as_mut()
            .expect("production BatteryStats UID constructor initializes process state");
        // An FGS-only change (FOREGROUND_SERVICE <-> BOUND_FOREGROUND_SERVICE)
        // must not stop/start process-state timers or resample CPU counters.
        if previous != next {
            let collections = &mut stats.collections;
            let summary = &mut stats.summary;
            let mut background_time_changed = |screen_off, running, realtime| {
                if screen_off {
                    collections.on_wake_background_time_changed(running, realtime);
                    summary.on_wake_background_time_changed(running, realtime);
                } else {
                    collections.on_job_background_time_changed(running, realtime);
                }
            };
            let transition = process.change_state(
                parent_uid,
                next,
                uptime_ms,
                elapsed_ms,
                &self.on_battery_time_base,
                self.on_battery_screen_off_time_base.is_running(),
                cpu,
                &mut self.cpu_frequencies,
                profile,
                clock.as_ref(),
                self.constants.record_usage_history,
                &mut background_time_changed,
            );
            let (previous_consumer_state, consumer_state) = transition?;
            if let Some(controller) = stats.wifi_controller_activity.as_mut() {
                controller.set_state(consumer_state, elapsed_ms)
                    .map_err(|error| BatteryStatsCallbackError(error).into_callback_failure())?;
            }
            if let Some(controller) = stats.bluetooth_controller_activity.as_mut() {
                controller.set_state(consumer_state, elapsed_ms)
                    .map_err(|error| BatteryStatsCallbackError(error).into_callback_failure())?;
            }
            // Uid.getOrCreateEnergyConsumerStatsIfSupportedLocked runs after the CPU,
            // mobile-radio and controller state updates, before external-sync scheduling.
            if stats.energy_consumer_stats.is_none() {
                if let Some(config) = &self.energy_config {
                    stats.energy_consumer_stats = Some(
                        native_framework::native_energy_consumer_stats::EnergyConsumerStats::new(
                            Arc::clone(config)));
                }
            }
            if let Some(energy) = stats.energy_consumer_stats.as_mut() {
                energy.set_state(consumer_state, elapsed_ms)
                    .map_err(|error| BatteryStatsCallbackError(error).into_callback_failure())?;
            }
            if crate::native_battery_stats_device_idle::uid_process_state::requires_external_stats_sync(
                previous_consumer_state, consumer_state) {
                // Sample the one live radio state at the original scheduling point.
                let mut flags = UPDATE_ON_PROC_STATE_CHANGE;
                if !matches!(self.mobile_radio_power_state, 2 | 3) {
                    flags &= !UPDATE_RADIO;
                }
                self.history_sync.cpu.schedule(
                    CpuSyncKind::ProcessState(flags),
                    self.constants._proc_state_change_collection_delay_ms,
                ).map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)?;
            }
        }
        if foreground_service != user_aware_service {
            stats.summary.note_foreground_service(user_aware_service, elapsed_ms,
                &self.on_battery_time_base);
            process.foreground_service = user_aware_service;
        }
        Ok(())
    }

    fn note_wakeup_alarm_locked(&mut self, event: super::WakeupAlarmEvent) {
        if let Some(source) = event.work_source {
            for entry in source.entries {
                self.note_package_wakeup_alarm(entry.uid as i32,
                    entry.package_name.as_deref().or(event.package.as_deref()),
                    event.tag.as_deref(), event.elapsed_ms, event.uptime_ms);
            }
            for chain in source.chains {
                self.note_package_wakeup_alarm(chain.first().map_or(-1, |node| node.uid as i32),
                    event.package.as_deref(), event.tag.as_deref(),
                    event.elapsed_ms, event.uptime_ms);
            }
        } else {
            self.note_package_wakeup_alarm(event.uid, event.package.as_deref(),
                event.tag.as_deref(), event.elapsed_ms, event.uptime_ms);
        }
    }

    fn note_package_wakeup_alarm(&mut self, uid: i32, package: Option<&str>,
        tag: Option<&str>, elapsed_ms: i64, uptime_ms: i64) {
        // Impl tests isOnBattery before getPackageStatsLocked. The Counter itself is bound
        // to the distinct, same global screen-off time base, not this first predicate.
        if !self.is_on_battery() { return; }
        let uid = self.map_uid(uid);
        let stats = self.uid_stats.entry(uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
        stats.collections.note_wakeup_alarm(package, tag, &self.on_battery_screen_off_time_base);
    }

    fn note_service_activity(&mut self, uid: i32, package: &str, service: &str,
        activity: crate::native_battery_stats_device_idle::uid_collections::ServiceActivity, elapsed_ms: i64, uptime_ms: i64) {
        let uid = self.map_uid(uid);
        let stats = self.uid_stats.entry(uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
        stats.collections.note_service(package, service, activity, uptime_ms,
            &self.on_battery_time_base);
    }

    fn note_vibrator_on(&mut self, uid: i32, duration: i64, elapsed_ms: i64, uptime_ms: i64) {
        let uid = self.map_uid(uid);
        let stats = self.uid_stats.entry(uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
        let base = &self.on_battery_time_base;
        stats.vibrator_on_timer.get_or_insert_with(|| crate::native_battery_stats_device_idle::batch_timer::BatchTimer::new(base))
            .add_duration(duration, elapsed_ms);
        // This reached Uid timer uses only the global on-battery base, not the Uid's
        // background time bases. Do not resample the service-captured clock values.
    }

    fn note_vibrator_off(&mut self, uid: i32, elapsed_ms: i64, uptime_ms: i64) {
        let uid = self.map_uid(uid);
        // getUidStatsLocked creates the Uid even for OFF, but OFF never creates its timer.
        let stats = self.uid_stats.entry(uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
        if let Some(timer) = &mut stats.vibrator_on_timer {
            timer.abort_last_duration(elapsed_ms);
        }
    }

    fn note_sync(&mut self, name: &str, uid: i32, start: bool,
        elapsed_ms: i64, uptime_ms: i64) -> BatteryStatsResult<()> {
        let uid = self.map_uid(uid);
        let name = name.to_utf16_vec();
        let max_names = if self.low_ram { 40 } else { 200 };
        let stats = self.uid_stats.entry(uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
        let background = &stats.process_state.as_ref().ok_or_else(||
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "BatteryStats Uid lacks background TimeBase"))?.background_time_base;
        if start {
            stats.collections.start_sync(&name, elapsed_ms, max_names,
                &self.on_battery_time_base, background);
        } else {
            stats.collections.stop_sync(&name, elapsed_ms,
                &self.on_battery_time_base, background);
        }
        let code = EVENT_SYNC | if start { EVENT_FLAG_START } else { EVENT_FLAG_FINISH };
        if self.active_events.update_state(code, &name, uid, 0)? {
            let mut access = self.calculator.for_history(&mut self.uid_stats,
                &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
            self.history.record_event(elapsed_ms, uptime_ms, code, name, uid, &mut access)?;
        }
        Ok(())
    }

    fn note_job(&mut self, name: &str, uid: i32, stop_reason: Option<i32>,
        elapsed_ms: i64, uptime_ms: i64) -> BatteryStatsResult<()> {
        let uid = self.map_uid(uid);
        let name = name.to_utf16_vec();
        let max_names = if self.low_ram { 40 } else { 200 };
        let stats = self.uid_stats.entry(uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
        let background = &stats.process_state.as_ref().ok_or_else(||
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "BatteryStats Uid lacks background TimeBase"))?.background_time_base;
        if let Some(reason) = stop_reason {
            stats.collections.stop_job(&name, elapsed_ms, &self.on_battery_time_base,
                background, self.on_battery_time_base.is_running(), reason);
        } else {
            stats.collections.start_job(&name, elapsed_ms, max_names,
                &self.on_battery_time_base, background);
        }
        let code = EVENT_JOB | if stop_reason.is_some() {
            EVENT_FLAG_FINISH } else { EVENT_FLAG_START };
        if self.active_events.update_state(code, &name, uid, 0)? {
            let mut access = self.calculator.for_history(&mut self.uid_stats,
                &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
            self.history.record_event(elapsed_ms, uptime_ms, code, name, uid, &mut access)?;
        }
        Ok(())
    }

    fn refresh_partial_timers(&mut self, elapsed_ms: i64) {
        let now = self.on_battery_screen_off_time_base
            .realtime(elapsed_ms.wrapping_mul(1000));
        let size = self.partial_timers.len();
        // StopwatchTimer.refreshTimersLocked walks the live pool in reverse. Timer identity
        // remains in the owning Uid row, while this Vec preserves the original pool order.
        for (uid, name) in self.partial_timers.iter().rev() {
            if let Some(stats) = self.uid_stats.get_mut(uid) {
                stats.collections.refresh_partial_pool(name, now, size);
            }
        }
    }

    fn update_partial_pool_sizes(&mut self) {
        let size = self.partial_timers.len();
        for (uid, name) in &self.partial_timers {
            if let Some(stats) = self.uid_stats.get_mut(uid) {
                stats.collections.set_partial_pool_size(name, size);
            }
        }
    }

    fn refresh_full_timers(&mut self, elapsed_ms: i64) {
        let now = self.on_battery_time_base.realtime(elapsed_ms.wrapping_mul(1000));
        let size = self.full_timers.len();
        for (uid, name) in self.full_timers.iter().rev() {
            if let Some(stats) = self.uid_stats.get_mut(uid) {
                stats.collections.refresh_full_pool(name, now, size);
            }
        }
    }

    fn update_full_pool_sizes(&mut self) {
        let size = self.full_timers.len();
        for (uid, name) in &self.full_timers {
            if let Some(stats) = self.uid_stats.get_mut(uid) {
                stats.collections.set_full_pool_size(name, size);
            }
        }
    }

    /// The reached no-WorkSource partial wakelock follows the same Impl global nesting,
    /// History, Uid and CPU-worker state as the synthetic screen wakelock. The optional
    /// `unimportant` distinguishes acquire from release without losing the original flag.
    // The original Impl entry keeps UID, PID, both names, wake type, logging flag and the
    // service-captured elapsed/uptime values distinct; grouping them changes no real API.
    #[allow(clippy::too_many_arguments)]
    fn note_wakelock(&mut self, uid: i32, pid: i32, name: &str,
        history_name: Option<&str>, kind: i32, unimportant: Option<bool>,
        elapsed_ms: i64, uptime_ms: i64) -> BatteryStatsResult<()> {
        self.note_wakelock_attributed(uid, pid, None, name, history_name, kind, unimportant,
            elapsed_ms, uptime_ms)
    }

    #[allow(clippy::too_many_arguments)]
    fn note_wakelock_attributed(&mut self, uid: i32, pid: i32,
        chain: Option<&native_framework::native_power_manager_interface::WorkChain>, name: &str,
        history_name: Option<&str>, kind: i32, unimportant: Option<bool>,
        elapsed_ms: i64, uptime_ms: i64) -> BatteryStatsResult<()> {
        if kind != WAKE_TYPE_PARTIAL && kind != WAKE_TYPE_FULL {
            return Err(format!("BatteryStats wake type {kind} needs original non-partial timer").into());
        }
        let mapped_uid = self.map_uid(uid);
        let starting = unimportant.is_some();
        if kind == WAKE_TYPE_PARTIAL {
        if starting { self.aggregate_last_wakeup_uptime_locked(elapsed_ms, uptime_ms); }
        let history_name = history_name.unwrap_or(name);
        let history_units = history_name.to_utf16_vec();
        if starting {
            if self.record_all_history && self.active_events.update_state(
                EVENT_WAKE_LOCK | EVENT_FLAG_START, &history_units, mapped_uid, 0)? {
                let mut access = self.calculator.for_history(&mut self.uid_stats,
                    &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
                self.history.record_event(elapsed_ms, uptime_ms,
                    EVENT_WAKE_LOCK | EVENT_FLAG_START, history_units.clone(), mapped_uid,
                    &mut access)?;
            }
            if self.wake_lock_nesting == 0 {
                self.wake_lock_important = !unimportant.unwrap_or(false);
                let mut access = self.calculator.for_history(&mut self.uid_stats,
                    &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
                self.history.record_wakelock_start_event(elapsed_ms, uptime_ms,
                    history_name, mapped_uid, &mut access)?;
            } else if !self.wake_lock_important && !unimportant.unwrap_or(false) {
                let mut access = self.calculator.for_history(&mut self.uid_stats,
                    &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
                if self.history.maybe_update_wakelock_tag(elapsed_ms, uptime_ms,
                    history_name, mapped_uid, &mut access)? {
                    self.wake_lock_important = true;
                }
            }
            self.wake_lock_nesting = self.wake_lock_nesting.wrapping_add(1);
        } else {
            self.wake_lock_nesting = self.wake_lock_nesting.wrapping_sub(1);
            if self.record_all_history && self.active_events.update_state(
                EVENT_WAKE_LOCK | EVENT_FLAG_FINISH, &history_units, mapped_uid, 0)? {
                let mut access = self.calculator.for_history(&mut self.uid_stats,
                    &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
                self.history.record_event(elapsed_ms, uptime_ms,
                    EVENT_WAKE_LOCK | EVENT_FLAG_FINISH, history_units, mapped_uid,
                    &mut access)?;
            }
            if self.wake_lock_nesting == 0 {
                let mut access = self.calculator.for_history(&mut self.uid_stats,
                    &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
                self.history.record_wakelock_stop_event(elapsed_ms, uptime_ms,
                    history_name, mapped_uid, &mut access)?;
            }
        }
        }
        if mapped_uid < 0 { return Ok(()); }
        if starting && mapped_uid != uid { self.increment_isolated_uid_ref_count(uid); }
        if self.on_battery_screen_off_time_base.is_running() {
            self.history_sync.cpu.schedule(CpuSyncKind::Wakelock,
                DELAY_UPDATE_WAKELOCKS_MS)?;
        }
        let max_names = if self.low_ram { 40 } else { 200 };
        let name_units = name.to_utf16_vec();
        let process_state = if kind == WAKE_TYPE_PARTIAL {
        let changes_pool = {
            let stats = self.uid_stats.entry(mapped_uid)
                .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
            if starting {
                stats.collections.partial_will_enter_pool(&name_units, max_names)
            } else {
                stats.collections.partial_will_leave_pool(&name_units)
            }
        };
        // StopwatchTimer.refreshTimersLocked is called only on a 0→1 / 1→0 transition.
        // Refreshing nested calls would truncate each heldUs / N remainder prematurely.
        if changes_pool { self.refresh_partial_timers(elapsed_ms); }
        let (process_state, pool_change) = {
            let stats = self.uid_stats.get_mut(&mapped_uid)
                .expect("getUidStatsLocked constructed the same Uid above");
            let process = stats.process_state.as_ref().ok_or(
                "BatteryStats Uid lacks its constructor process state")?;
            let background = &process.screen_off_background_time_base;
            let change = if starting {
                let (selected, first) = stats.collections.start_partial_wakelock(
                    pid, &name_units, elapsed_ms, max_names,
                    &self.on_battery_screen_off_time_base, background);
                stats.summary.start_aggregated_partial_wakelock(elapsed_ms,
                    &self.on_battery_screen_off_time_base, background);
                first.then_some((true, selected))
            } else {
                let stopped = stats.collections.stop_partial_wakelock(pid, &name_units,
                    elapsed_ms, &self.on_battery_screen_off_time_base, background);
                stats.summary.stop_aggregated_partial_wakelock(elapsed_ms,
                    &self.on_battery_screen_off_time_base, background);
                stopped.map(|selected| (false, selected))
            };
            (i32::from(process.state), change)
        };
        if let Some((added, selected)) = pool_change {
            if added {
                self.partial_timers.push((mapped_uid, selected));
            } else if let Some(position) = self.partial_timers.iter().position(|(entry_uid, entry_name)|
                *entry_uid == mapped_uid && *entry_name == selected) {
                self.partial_timers.remove(position);
            }
            self.update_partial_pool_sizes();
        }
        process_state
        } else {
            let changes_pool = {
                let stats = self.uid_stats.entry(mapped_uid)
                    .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
                if starting { stats.collections.full_will_enter_pool(&name_units, max_names) }
                else { stats.collections.full_will_leave_pool(&name_units) }
            };
            if changes_pool { self.refresh_full_timers(elapsed_ms); }
            let pool_change = {
                let stats = self.uid_stats.get_mut(&mapped_uid)
                    .expect("getUidStatsLocked constructed the same Uid above");
                if starting {
                    let (selected, first) = stats.collections.start_full_wakelock(
                        &name_units, elapsed_ms, max_names, &self.on_battery_time_base);
                    first.then_some((true, selected))
                } else {
                    stats.collections.stop_full_wakelock(&name_units, elapsed_ms,
                        &self.on_battery_time_base).map(|selected| (false, selected))
                }
            };
            if let Some((added, selected)) = pool_change {
                if added { self.full_timers.push((mapped_uid, selected)); }
                else if let Some(position) = self.full_timers.iter().position(|(entry_uid, entry_name)|
                    *entry_uid == mapped_uid && *entry_name == selected) {
                    self.full_timers.remove(position);
                }
                self.update_full_pool_sizes();
            }
            i32::from(self.uid_stats.get(&mapped_uid)
                .expect("same original Uid after full timer update").process_state.as_ref()
                .ok_or("BatteryStats Uid lacks its constructor process state")?.state)
        };
        // Original getPowerManagerWakeLockLevel: FULL statistics are emitted as
        // PowerManager.FULL_WAKE_LOCK, not the source SCREEN_BRIGHT level or PARTIAL.
        let level = if kind == WAKE_TYPE_FULL { 26 } else { 1 };
        if let Some(chain) = chain {
            // WorkChain.getUids/getTags copy only the active prefix. Its full backing arrays
            // remain on the retained WorkSource for diffChains equality and Parcel semantics.
            let count = usize::try_from(chain.size)?;
            let uids = chain.uids.get(..count).ok_or("WorkChain active UID prefix is invalid")?;
            let tags = chain.tags.get(..count).ok_or("WorkChain active tag prefix is invalid")?;
            let views = tags.iter().map(|tag| ChainedTag {
                data: tag.as_ref().map_or(std::ptr::null(), |tag| tag.as_ptr()),
                length: tag.as_ref().map_or(0, String::len),
            }).collect::<Vec<_>>();
            unsafe { native_battery_chained_wakelock_state_changed(uids.as_ptr(),
                views.as_ptr(), count, name.as_ptr(), name.len(), level, i32::from(starting),
                process_state); }
        } else {
            let atom_uid = self.isolated_uids.get(&uid).copied().unwrap_or(uid);
            unsafe { native_battery_wakelock_state_changed(atom_uid, name.as_ptr(), name.len(),
                level, i32::from(starting), process_state); }
        }
        if !starting && mapped_uid != uid {
            self.maybe_remove_isolated_uid(uid, elapsed_ms, uptime_ms)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn note_wakelock_from_source(&mut self,
        source: Option<&native_framework::native_power_manager_interface::WorkSource>, pid: i32, name: &str,
        history_name: Option<&str>, kind: i32, unimportant: Option<bool>,
        elapsed_ms: i64, uptime_ms: i64) -> BatteryStatsResult<()> {
        // Impl's first ws.size() dereference happens on the Handler under mStats, not at
        // the Binder or Service mLock boundary. Alarm supplies non-null WorkSource.
        let source = source.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("WorkSource is null")))?;
        for entry in &source.entries {
            self.note_wakelock_attributed(entry.uid as i32, pid, None, name, history_name,
                kind, unimportant, elapsed_ms, uptime_ms)?;
        }
        for chain in &source.chains {
            let uid = if chain.size > 0 { chain.uids[0] }
                else { -1 };
            self.note_wakelock_attributed(uid, pid, Some(chain), name, history_name,
                kind, unimportant, elapsed_ms, uptime_ms)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn note_change_wakelock_from_source(&mut self,
        source: Option<&native_framework::native_power_manager_interface::WorkSource>, pid: i32, name: &str,
        history_name: Option<&str>, kind: i32,
        new_source: Option<&native_framework::native_power_manager_interface::WorkSource>, new_pid: i32,
        new_name: &str, new_history_name: Option<&str>, new_kind: i32,
        new_unimportant: bool, elapsed_ms: i64, uptime_ms: i64) -> BatteryStatsResult<()> {
        let source = source.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("old WorkSource is null")))?;
        let new_source = new_source.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("new WorkSource is null")))?;
        // WorkSource.diffChains uses List.contains/WorkChain.equals over complete arrays,
        // returning original-order new and gone lists before any start/stop side effect.
        let gone_chains = source.chains.iter().filter(|chain|
            !new_source.chains.contains(chain)).collect::<Vec<_>>();
        let new_chains = new_source.chains.iter().filter(|chain|
            !source.chains.contains(chain)).collect::<Vec<_>>();
        // Start all new UID entries first, then only newly added WorkChains, preserving
        // global wakelock nesting/history while the attribution changes.
        for entry in &new_source.entries {
            self.note_wakelock_attributed(entry.uid as i32, new_pid, None, new_name,
                new_history_name, new_kind, Some(new_unimportant), elapsed_ms, uptime_ms)?;
        }
        for chain in new_chains {
            let uid = if chain.size > 0 { chain.uids[0] }
                else { -1 };
            self.note_wakelock_attributed(uid, new_pid, Some(chain), new_name,
                new_history_name, new_kind, Some(new_unimportant), elapsed_ms, uptime_ms)?;
        }
        for entry in &source.entries {
            self.note_wakelock_attributed(entry.uid as i32, pid, None, name, history_name,
                kind, None, elapsed_ms, uptime_ms)?;
        }
        for chain in gone_chains {
            let uid = if chain.size > 0 { chain.uids[0] }
                else { -1 };
            self.note_wakelock_attributed(uid, pid, Some(chain), name, history_name,
                kind, None, elapsed_ms, uptime_ms)?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn note_usb_connection_state(
        &mut self,
        connected: bool,
        elapsed_realtime_millis: i64,
        uptime_millis: i64,
    ) -> BatteryStatsResult<()> {
        if self.usb_data_connected == Some(connected) {
            return Ok(());
        }
        self.usb_data_connected = Some(connected);
        let mut access = self.calculator.for_history(
            &mut self.uid_stats,
            &self.history_sync,
            Some(self.history_sync.platform_idle.as_ref()),
        );
        if connected {
            self.history.record_state2_start_event(
                elapsed_realtime_millis,
                uptime_millis,
                STATE2_USB_DATA_LINK_FLAG,
                &mut access,
            )?;
        } else {
            self.history.record_state2_stop_event(
                elapsed_realtime_millis,
                uptime_millis,
                STATE2_USB_DATA_LINK_FLAG,
                &mut access,
            )?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn usb_connection_state_unknown(&self) -> bool {
        self.usb_data_connected.is_none()
    }

    pub(in crate::native_battery_stats_device_idle) fn update_constants(
        &mut self,
        raw: Option<&str>,
        charging_delay_override: i32,
    ) -> (bool, Option<String>, bool, i64) {
        let (malformed, unexpected_modem_model) =
            self.constants.update(raw, charging_delay_override);
        self.battery_level_collection_delay_millis =
            self.constants.battery_level_collection_delay_ms;
        self.history
            .set_max_history_files(self.constants.max_history_files);
        self.history
            .set_max_history_buffer_size(self.constants.max_history_buffer);
        (
            malformed,
            unexpected_modem_model,
            self.constants.track_cpu_active_cluster_time,
            self.constants.kernel_uid_readers_throttle_time_ms,
        )
    }

    pub(in crate::native_battery_stats_device_idle) fn update_charging_state_delay(&mut self, override_millis: i32) {
        self.constants.update_charging_delay(override_millis);
    }

    pub(in crate::native_battery_stats_device_idle) fn battery_plugged_in(&self) -> bool {
        self.battery_plugged_in
    }

    pub(in crate::native_battery_stats_device_idle) fn is_on_battery(&self) -> bool {
        self.on_battery
    }

    pub(in crate::native_battery_stats_device_idle) fn is_charging(&self) -> bool { self.charging }

    fn set_charging_locked(&mut self, charging: bool, owner: &Arc<super::Inner>)
        -> BatteryStatsResult<bool> {
        if let Some(handler) = &owner.impl_events {
            handler.handler().remove_callbacks(self.defer_set_charging, None);
        }
        if self.charging == charging { return Ok(false); }
        self.charging = charging;
        self.history.set_charging_state(charging);
        if let Some(handler) = &owner.impl_events {
            match handler.send(ImplEvent::ReportCharging(Arc::clone(owner)),
                MessageOptions { what: 3, ..MessageOptions::default() }) {
                Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(true)
    }

    pub(in crate::native_battery_stats_device_idle) fn set_system_ready(&mut self) {
        self.system_ready = true;
    }

    pub(in crate::native_battery_stats_device_idle) fn set_battery_reset_listener(
        &mut self, listener: Arc<crate::native_battery_stats_device_idle::usage_stats_store::BatteryUsageStatsStore>,
    ) {
        self.battery_reset_listener = Some(listener);
    }

    fn prepare_for_battery_stats_reset(&self, reason: i32) -> BatteryStatsResult<()> {
        if let Some(listener) = &self.battery_reset_listener {
            listener.prepare_for_battery_stats_reset(self, reason)?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn reset_while_plugged_in_hours(&self) -> i32 {
        self.constants.reset_while_plugged_in_minimum_duration_hours
    }

    pub(in crate::native_battery_stats_device_idle) fn maybe_reset_while_plugged_in(&mut self) -> BatteryStatsResult<bool> {
        let elapsed = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
        if self.no_auto_reset
            || !self.system_ready
            || !self.history.is_reset_enabled()
            || elapsed
                < self.battery_plugged_in_realtime_millis.wrapping_add(
                    i64::from(self.reset_while_plugged_in_hours()).wrapping_mul(3_600_000),
                )
            || elapsed
                < self.realtime_start_millis.wrapping_add(
                    i64::from(self.reset_while_plugged_in_hours()).wrapping_mul(3_600_000),
                )
        {
            return Ok(false);
        }
        native_framework::native_log_output::info(
            native_framework::native_log_output::SYSTEM,
            "BatteryStatsImpl",
            &format!(
                "Resetting due to long plug in duration. elapsed time = {elapsed} ms, last plug in time = {} ms, last reset time = {}",
                self.battery_plugged_in_realtime_millis, self.realtime_start_millis
            ),
        );
        let elapsed_us = elapsed.wrapping_mul(1000);
        let uptime_us = self.clock.uptime_millis().wrapping_mul(1000);
        self.prepare_for_battery_stats_reset(
            crate::native_battery_stats_device_idle::usage_stats_store::RESET_REASON_PLUGGED_IN_FOR_LONG_DURATION)?;
        self.on_battery_time_base.init(uptime_us, elapsed_us);
        self.on_battery_screen_off_time_base.init(uptime_us, elapsed_us);
        self.interactive_timer.reset(elapsed_us, &self.on_battery_time_base);
        self.screen.reset(elapsed_us, &self.on_battery_time_base);
        self.uid_stats.retain(|_, uid| {
            uid.summary.reset_user_activity();
            let mut active = uid.summary.reset_foreground_activity(
                elapsed_us, &self.on_battery_time_base);
            active |= uid.collections.reset_full_wakelocks(elapsed_us, &self.on_battery_time_base);
            let vibrator_active = uid
                .vibrator_on_timer
                .as_mut()
                .map_or(false, |timer| !timer.reset(elapsed_us));
            if !vibrator_active {
                uid.vibrator_on_timer = None;
            }
            active |= vibrator_active;
            if let Some(process_state) = uid.process_state.as_mut() {
                active |= process_state.reset(uptime_us, elapsed_us, &self.on_battery_time_base);
            }
            if let Some(energy) = uid.energy_consumer_stats.as_mut() {
                energy.reset();
            }
            uid.last_user_ms = 0;
            uid.last_system_ms = 0;
            uid.current_user_ms = 0;
            uid.current_system_ms = 0;
            uid.cpu = UidBatteryCpuTimes::default();
            uid.collections.reset_packages();
            uid.binder = UidBinderCallAccounting::default();
            active
        });
        self.rpm_timers.clear();
        self.screen_off_rpm_timers.clear();
        self.kernel_wakelock_timers.clear();
        self.wakeup_reason_timers.clear();
        self.kernel_memory_timers.clear();
        self.rail_stats.reset_totals();
        if let Some(energy) = self.global_energy_consumer_stats.as_mut() {
            energy.reset();
        }
        let mut access = self.calculator.for_history(
            &mut self.uid_stats,
            &self.history_sync,
            Some(self.history_sync.platform_idle.as_ref()),
        );
        self.history.reset(&mut access)?;
        // resetAllStatsLocked persists the empty post-reset state before the current battery
        // state and still-active events are written into the new in-memory history batch.
        self.history.write_history()?;
        self.realtime_start_millis = elapsed;
        let uptime = native_framework::native_handler_runtime::uptime_millis() as i64;
        let mut access = self.calculator.for_history(
            &mut self.uid_stats,
            &self.history_sync,
            Some(self.history_sync.platform_idle.as_ref()),
        );
        self.history
            .write_history_item(elapsed, uptime, &mut access)?;
        let mut active = Vec::new();
        for code in 0..EVENT_COUNT {
            if code == EVENT_PROC && !self.constants.record_usage_history {
                continue;
            }
            let Some(names) = self.active_events.state_for_event(code)? else {
                continue;
            };
            for (name, uids) in names {
                for uid in uids.keys() {
                    active.push((code, name.clone(), *uid));
                }
            }
        }
        for (code, name, uid) in active {
            let mut access = self.calculator.for_history(
                &mut self.uid_stats,
                &self.history_sync,
                Some(self.history_sync.platform_idle.as_ref()),
            );
            self.history
                .record_event(elapsed, uptime, code, name, uid, &mut access)?;
        }
        Ok(true)
    }

    pub(in crate::native_battery_stats_device_idle) fn init_energy_consumer_stats(
        &mut self,
        config: Option<EnergyConsumerConfig>,
    ) -> Result<(), String> {
        if self.energy_config.is_some()
            && self.energy_config.as_deref() != config.as_ref()
        {
            // The original replaces Config/GlobalStats, then resets all statistics for
            // incompatible bucket sets. That full reset callback/persistence chain is
            // not yet wired; do not leave existing Uids referencing an old Config.
            return Err("BatteryStats incompatible energy configuration reset is not wired".to_owned());
        }
        self.energy_config = config.map(Arc::new);
        self.global_energy_consumer_stats = self.energy_config.as_ref().map(|config| {
            native_framework::native_energy_consumer_stats::EnergyConsumerStats::new(Arc::clone(config))
        });
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn apply_energy_consumer_delta(
        &mut self,
        delta: EnergyConsumerDelta,
        update_flags: u32,
    ) -> Result<(), String> {
        let on_battery = self.external_on_battery.unwrap_or(self.on_battery);
        if !on_battery || self.global_energy_consumer_stats.is_none() {
            return Ok(());
        }
        let EnergyConsumerDelta {
            bluetooth_charge_uc,
            cpu_cluster_charge_uc,
            display_charge_uc,
            gnss_charge_uc,
            mobile_radio_charge_uc,
            wifi_charge_uc,
            camera_charge_uc,
            other_total_charge_uc,
            other_uid_charges_uc,
        } = delta;
        // The worker's CPU update precedes the standalone energy consumers in AOSP and does
        // not test mIgnoreNextExternalStats. Preserve that order even during a pending reset.
        if let Some(cpu) = cpu_cluster_charge_uc {
            let total = cpu.into_iter().fold(0_i64, |total, charge| total.wrapping_add(charge));
            self.add_standard_energy(POWER_BUCKET_CPU, total)?;
        }
        if self.ignore_next_external_stats {
            // The worker has already advanced its EnergyConsumerSnapshot. Standalone energy
            // consumers discard pre-reset charge until the full collection is flushed.
            return Ok(());
        }
        // The original Worker passes radio energy only with a non-null ModemActivityInfo,
        // which it requests only under UPDATE_RADIO. The first CACHED_EMPTY sync clears
        // that flag for the initial LOW radio state, so its HAL charge is deliberately
        // not an independent global energy update.
        if update_flags & UPDATE_RADIO != 0 && mobile_radio_charge_uc > 0 {
            return Err("BatteryStats modem controller/UID energy attribution is not wired".to_owned());
        }
        if update_flags & UPDATE_WIFI != 0 && wifi_charge_uc > 0 {
            return Err("BatteryStats Wi-Fi controller/UID energy attribution is not wired".to_owned());
        }
        if update_flags & UPDATE_BT != 0 && bluetooth_charge_uc > 0 {
            return Err("BatteryStats Bluetooth controller/UID energy attribution is not wired".to_owned());
        }
        // Bluetooth, display, mobile-radio and Wi-Fi charge is consumed together with the
        // matching controller activity and state snapshots. Advancing the shared HAL snapshot is
        // still required when those Context services are absent, exactly as in the Java worker.
        if let Some(charges) = display_charge_uc {
            for (index, charge) in charges.into_iter().enumerate() {
                let state = self.external_screen_states.get(index).copied().unwrap_or_else(|| {
                    self.external_overall_state.unwrap_or_else(|| {
                        if self.external_screen_off.unwrap_or(true) { 1 } else { 2 }
                    })
                });
                let bucket = match state {
                    2 | 5 | 6 => POWER_BUCKET_SCREEN_ON,
                    3 | 4 => POWER_BUCKET_SCREEN_DOZE,
                    _ => POWER_BUCKET_SCREEN_OTHER,
                };
                self.add_standard_energy(bucket, charge)?;
            }
        }
        self.add_standard_energy(POWER_BUCKET_GNSS, gnss_charge_uc)?;
        self.add_standard_energy(POWER_BUCKET_CAMERA, camera_charge_uc)?;

        let (Some(totals), Some(uid_charges)) =
            (other_total_charge_uc, other_uid_charges_uc)
        else {
            return Ok(());
        };
        let config = Arc::clone(self.energy_config.as_ref()
            .expect("global EnergyConsumerStats retains the same Config"));
        for (ordinal, total) in totals.into_iter().enumerate() {
            if total <= 0 || ordinal >= config.custom_bucket_names.len() {
                continue;
            }
            self.global_energy_consumer_stats
                .as_mut()
                .expect("global EnergyConsumerStats installed with Config")
                .update_custom_bucket(ordinal, total, self.clock.elapsed_realtime_millis())?;
            let Some(Some(charges)) = uid_charges.get(ordinal) else {
                continue;
            };
            for (&uid, &charge) in charges {
                if charge == 0 {
                    continue;
                }
                let mapped_uid = self.map_uid(uid);
                let Some(uid_stats) = self.uid_stats.get_mut(&mapped_uid) else {
                    if !(99_000..=99_999).contains(&mapped_uid.rem_euclid(100_000)) {
                        native_framework::native_log_output::warning(
                            native_framework::native_log_output::SYSTEM,
                            "BatteryStatsImpl",
                            &format!(
                                "Received EnergyConsumer charge {total} for custom bucket {ordinal} for non-existent uid {mapped_uid}"
                            ),
                        );
                    }
                    continue;
                };
                let energy = uid_stats.energy_consumer_stats.get_or_insert_with(|| {
                    native_framework::native_energy_consumer_stats::EnergyConsumerStats::new(Arc::clone(&config))
                });
                energy.update_custom_bucket(
                    ordinal,
                    charge,
                    self.clock.elapsed_realtime_millis(),
                )?;
            }
        }
        Ok(())
    }

    fn add_standard_energy(&mut self, bucket: usize, charge_uc: i64) -> Result<(), String> {
        if charge_uc <= 0 {
            return Ok(());
        }
        if let Some(energy) = self.global_energy_consumer_stats.as_mut() {
            energy.update_standard_bucket(bucket, charge_uc, self.clock.elapsed_realtime_millis())?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn should_fill_low_power_stats(&self, elapsed_realtime_millis: i64) -> bool {
        elapsed_realtime_millis.wrapping_sub(self.last_rpm_stats_update_time_millis) >= 1_000
    }

    pub(in crate::native_battery_stats_device_idle) fn update_rpm_stats(&mut self, stats: RpmStats, elapsed_realtime_millis: i64) {
        self.last_rpm_stats_update_time_millis = elapsed_realtime_millis;
        for (subsystem, states) in stats.subsystems {
            for (state, value) in states {
                let timer = self
                    .rpm_timers
                    .entry(Some(format!("{subsystem}.{state}").to_utf16_vec()))
                    .or_default();
                timer.set_time_base_running(self.on_battery);
                timer.update(value.time_ms.wrapping_mul(1_000), value.count);
            }
        }
    }

    fn update_kernel_stats(&mut self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if let Some(snapshot) = self.kernel_wakelock_reader.read() {
            for (name, entry) in snapshot.entries {
                let timer = self.kernel_wakelock_timers
                    .entry(Some(name.to_utf16_vec())).or_default();
                // The original timer uses mOnBatteryScreenOffTimeBase. Retain the reported
                // sample until the real display state reaches this owner; on-battery is not an
                // acceptable substitute for screen-off.
                timer.update(entry.total_time_us, entry.count);
                timer.update_version = entry.version;
            }
            let mut stale = 0;
            for timer in self.kernel_wakelock_timers.values_mut() {
                if timer.update_version != snapshot.version {
                    timer.end_sample();
                    stale += 1;
                }
            }
            if self.kernel_wakelock_timers.is_empty() {
                native_framework::native_log_wtf::wtf_stack(
                    native_framework::native_log_output::SYSTEM,
                    "BatteryStatsImpl",
                    "All kernel wakelocks had time of zero",
                );
            }
            if stale == self.kernel_wakelock_timers.len() {
                native_framework::native_log_wtf::wtf_stack(
                    native_framework::native_log_output::SYSTEM,
                    "BatteryStatsImpl",
                    &format!(
                        "All kernel wakelocks were set stale. new version={}",
                        snapshot.version
                    ),
                );
            }
        } else {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM,
                "BatteryStatsImpl",
                "Couldn't get kernel wake lock stats",
            );
        }

        self.kernel_memory_bandwidth_reader.update_stats()?;
        let entries = self.kernel_memory_bandwidth_reader.get_bandwidth_entries();
        let entries = entries.lock().unwrap_or_else(|error| error.into_inner());
        for index in 0..entries.size() {
            let timer = self.kernel_memory_timers.entry(entries.key_at(index)?).or_default();
            timer.set_time_base_running(self.on_battery);
            timer.update(entries.value_at(index)?, 1);
        }
        Ok(())
    }

    fn apply(&mut self, update: BatteryStateUpdate, owner: &Arc<super::Inner>)
        -> BatteryStatsResult<Option<bool>> {
        let temperature = update.temperature_tenths_celsius.max(0);
        let on_battery = update.plug_type == 0 && update.status != 1;
        let history_state = BatteryState {
            level: update.level as i8,
            status: update.status as i8,
            health: update.health as i8,
            plug_type: update.plug_type as i8,
            temperature: temperature as i16,
            voltage: update.voltage_millivolts as u16,
            charge_uah: update.charge_uah,
        };
        let had_level = self.have_level;
        let previous_level = self.level;
        if !self.have_level {
            self.have_level = true;
            self.last_charge_step_level = update.level;
            if on_battery == self.on_battery {
                self.history.set_plugged_in_state(!on_battery);
            }
            self.history.set_charging_state(true);
            self.history.set_battery_state(history_state.clone());
            if on_battery || (update.level < 96 && update.status != 1) {
                let mut access = self.calculator.for_history(
                    &mut self.uid_stats,
                    &self.history_sync,
                    Some(self.history_sync.platform_idle.as_ref()),
                );
                self.history.start_recording_history(
                    update.elapsed_realtime_millis,
                    update.uptime_millis,
                    true,
                    &mut access,
                )?;
            }
        }
        if had_level && (previous_level != update.level || self.on_battery != on_battery) {
            self.daily.record_if_needed(update.level >= 100 && on_battery,
                update.current_time_millis, &mut self.daily_discharge_step_tracker,
                &mut self.daily_charge_step_tracker)?;
        }
        let mut changed = self.status != update.status
            || self.health != update.health
            || self.plug_type != update.plug_type
            || self.level != update.level
            || temperature >= self.temperature.wrapping_add(10)
            || temperature <= self.temperature.wrapping_sub(10)
            || update.voltage_millivolts > self.voltage.wrapping_add(20)
            || update.voltage_millivolts < self.voltage.wrapping_sub(20)
            || update.charge_uah >= self.charge_uah.wrapping_add(10)
            || update.charge_uah <= self.charge_uah.wrapping_sub(10)
            || self.on_battery != on_battery;
        // setOnBatteryLocked handles plug transitions separately from the same-plug sample
        // branch. In particular plugging in does not itself set mCharging, even above 90%.
        if self.on_battery != on_battery {
            if on_battery {
                if self.charging { changed |= self.set_charging_locked(false, owner)?; }
            } else {
                self.last_charge_step_level = update.level;
            }
        } else if on_battery {
            changed |= self.set_charging_locked(false, owner)?;
        } else {
            if update.level >= 90 {
                changed |= self.set_charging_locked(true, owner)?;
            } else if !self.charging {
                if let Some(handler) = &owner.impl_events {
                    match self.last_charge_step_level.cmp(&update.level) {
                        std::cmp::Ordering::Less => {
                            if !handler.handler().has_callback(self.defer_set_charging, None) {
                                match handler.send_delayed(ImplEvent::DeferSetCharging(Arc::clone(owner)),
                                    self.constants._battery_charged_delay_ms.max(0) as u64,
                                    MessageOptions { callback_token: Some(self.defer_set_charging),
                                        ..MessageOptions::default() }) {
                                    Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => {}
                                    Err(error) => return Err(error.into()),
                                }
                            }
                        }
                        std::cmp::Ordering::Greater => {
                            handler.handler().remove_callbacks(self.defer_set_charging, None);
                        }
                        std::cmp::Ordering::Equal => {}
                    }
                }
            } else if self.last_charge_step_level > update.level {
                changed |= self.set_charging_locked(false, owner)?;
            }
            self.last_charge_step_level = update.level;
        }
        if self.on_battery != on_battery {
            let elapsed_us = update.elapsed_realtime_millis.wrapping_mul(1000);
            if self.on_battery_time_base.set_running(
                on_battery, update.uptime_millis.wrapping_mul(1000), elapsed_us) {
                if !on_battery {
                    self.interactive_timer.on_time_stopped(self.on_battery_time_base.realtime(elapsed_us));
                    self.global_timer_summary.power_save_time_stopped(
                        self.on_battery_time_base.realtime(elapsed_us));
                    self.screen.on_time_stopped(self.on_battery_time_base.realtime(elapsed_us));
                }
                for uid in self.uid_stats.values_mut() {
                    for child in uid.child_uids.values() {
                        child.active.set_enabled(on_battery, update.elapsed_realtime_millis);
                    }
                    if !on_battery {
                        uid.collections.on_full_wake_time_stopped(
                            self.on_battery_time_base.realtime(elapsed_us));
                        uid.summary.foreground_activity_time_stopped(
                            self.on_battery_time_base.realtime(elapsed_us));
                    }
                    uid.collections.on_job_main_time_changed(on_battery,
                        self.on_battery_time_base.realtime(elapsed_us));
                    if let Some(timer) = &mut uid.vibrator_on_timer {
                        if on_battery { timer.on_time_started(elapsed_us); }
                        else { timer.on_time_stopped(elapsed_us); }
                    }
                    if let Some(process) = &mut uid.process_state {
                        let old_background_running = process.background_time_base.is_running();
                        if !on_battery {
                            process.on_battery_time_stopped(
                                self.on_battery_time_base.realtime(elapsed_us),
                            );
                        }
                        process.update_on_battery_time_base(
                            on_battery,
                            update.uptime_millis,
                            update.elapsed_realtime_millis,
                        );
                        if old_background_running != process.background_time_base.is_running() {
                            uid.collections.on_job_background_time_changed(
                                process.background_time_base.is_running(),
                                process.background_time_base.realtime(elapsed_us));
                        }
                    }
                }
            }
            for timer in self.rpm_timers.values_mut() {
                timer.set_time_base_running(on_battery);
            }
            for timer in self.kernel_memory_timers.values_mut() {
                timer.set_time_base_running(on_battery);
            }
            for timer in self.wakeup_reason_timers.values_mut() {
                timer.set_time_base_running(on_battery);
            }
        }
        // BatteryStatsImpl.updateTimeBasesLocked sets the screen-off base after the global
        // on-battery base and after each Uid background observer has seen that first change.
        let screen_off = self.screen_sync_snapshot().on_battery_screen_off;
        let elapsed_us = update.elapsed_realtime_millis.wrapping_mul(1000);
        if self.on_battery_screen_off_time_base.set_running(
            on_battery && screen_off,
            update.uptime_millis.wrapping_mul(1000),
            elapsed_us,
        ) {
            let running = self.on_battery_screen_off_time_base.is_running();
            let realtime = self.on_battery_screen_off_time_base.realtime(elapsed_us);
            for uid in self.uid_stats.values_mut() {
                uid.collections.on_wake_screen_off_time_changed(running, realtime);
                uid.summary.on_wake_screen_off_time_changed(running, realtime);
                if let Some(process) = &mut uid.process_state {
                    let old_background = process.screen_off_background_time_base.is_running();
                    process.update_screen_off_time_base(
                        on_battery && screen_off,
                        update.uptime_millis,
                        update.elapsed_realtime_millis,
                    );
                    if old_background != process.screen_off_background_time_base.is_running() {
                        let background = process.screen_off_background_time_base.is_running();
                        let realtime = process.screen_off_background_time_base.realtime(elapsed_us);
                        uid.collections.on_wake_background_time_changed(background, realtime);
                        uid.summary.on_wake_background_time_changed(background, realtime);
                    }
                }
            }
        }
        let plug_transition = (!had_level || self.on_battery != on_battery).then_some(!on_battery);
        if let Some(plugged_in) = plug_transition {
            self.battery_plugged_in = plugged_in;
            if plugged_in {
                self.battery_plugged_in_realtime_millis = update.elapsed_realtime_millis;
            }
        }
        self.on_battery = on_battery;
        self.status = update.status;
        self.health = update.health;
        self.plug_type = update.plug_type;
        self.level = update.level;
        self.temperature = temperature;
        self.voltage = update.voltage_millivolts;
        self.charge_uah = update.charge_uah;
        self.full_charge_uah = update.full_charge_uah;
        self.charge_time_to_full_seconds = update.charge_time_to_full_seconds;
        self.history.set_battery_state(history_state);
        if had_level && previous_level != update.level {
            self.history_sync.cpu.schedule(
                CpuSyncKind::BatteryLevel,
                self.battery_level_collection_delay_millis,
            )?;
        }
        if changed {
            let mut access = self.calculator.for_history(
                &mut self.uid_stats,
                &self.history_sync,
                Some(self.history_sync.platform_idle.as_ref()),
            );
            self.history.write_history_item(
                update.elapsed_realtime_millis,
                update.uptime_millis,
                &mut access,
            )?;
        }
        Ok(plug_transition)
    }

    pub(in crate::native_battery_stats_device_idle) fn record_device_idle(
        &mut self,
        event: super::DeviceIdleEvent,
    ) -> BatteryStatsResult<()> {
        let uid = self.map_uid(event.uid);
        let name: Vec<u16> = event.name.to_utf16_vec();
        let changed = self
            .active_events
            .update_state(event.code, &name, uid, 0)?;
        if changed {
            let mut access = self.calculator.for_history(
                &mut self.uid_stats,
                &self.history_sync,
                Some(self.history_sync.platform_idle.as_ref()),
            );
            self.history.record_event(
                event.elapsed_realtime_millis,
                event.uptime_millis,
                event.code,
                name,
                uid,
                &mut access,
            )?;
        }
        Ok(())
    }

    fn note_alarm_start_or_finish_locked(&mut self, event: super::AlarmHistoryEvent)
        -> BatteryStatsResult<()> {
        // Do not move this gate to the service: permission, copying, clocks and Handler.post
        // happen even when the original default does not record full alarm history.
        if !self.record_all_history { return Ok(()); }
        if event.work_source.as_ref().map_or(false, |source|
            source.entries.is_empty() && source.chains.is_empty()) {
            // A non-null empty source iterates neither branch and does not dereference name.
            return Ok(());
        }
        let Some(name) = event.name else {
            // The existing tracker/HistoryTag ABI has no nullable name. A true full-history
            // input must close that original null/WTF path rather than substitute an empty tag.
            return Err(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "BatteryStats full alarm history nullable-name path is unfinished").into());
        };
        let name = name.to_utf16_vec();
        if let Some(work_source) = event.work_source {
            // Preserve the original entry order, then WorkChain order. Duplicate/mapped UIDs
            // pass through the same active-event transition and may suppress a history record.
            for entry in work_source.entries {
                self.record_alarm_event(event.code, &name, entry.uid as i32,
                    event.elapsed_realtime_millis, event.uptime_millis)?;
            }
            for chain in work_source.chains {
                let uid = chain.first().map_or(-1, |node| node.uid as i32);
                self.record_alarm_event(event.code, &name, uid,
                    event.elapsed_realtime_millis, event.uptime_millis)?;
            }
        } else {
            self.record_alarm_event(event.code, &name, event.uid,
                event.elapsed_realtime_millis, event.uptime_millis)?;
        }
        Ok(())
    }

    fn record_alarm_event(&mut self, code: i32, name: &[u16], uid: i32,
        elapsed_ms: i64, uptime_ms: i64) -> BatteryStatsResult<()> {
        let uid = self.map_uid(uid);
        if self.active_events.update_state(code, name, uid, 0)? {
            let mut access = self.calculator.for_history(&mut self.uid_stats,
                &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
            self.history.record_event(elapsed_ms, uptime_ms, code, name.to_vec(), uid, &mut access)?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn record_external_stats_collection(
        &mut self,
        reason: &str,
        elapsed_realtime_millis: i64,
        uptime_millis: i64,
    ) -> BatteryStatsResult<()> {
        let mut access = self.calculator.for_history(
            &mut self.uid_stats,
            &self.history_sync,
            Some(self.history_sync.platform_idle.as_ref()),
        );
        self.history.record_event(
            elapsed_realtime_millis,
            uptime_millis,
            0x000e,
            reason.to_utf16_vec(),
            0,
            &mut access,
        )?;
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn update_rail_stats(&mut self) {
        self.rail_stats.update();
    }

    fn note_binder_call_stats(
        &mut self,
        work_source_uid: i32,
        incremental_call_count: i64,
        call_stats: Vec<BinderCallStat>,
        elapsed_realtime_millis: i64,
        uptime_millis: i64,
    ) {
        let uid = &mut self.uid_stats.entry(work_source_uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_realtime_millis, uptime_millis)))
            .binder;
        uid.binder_call_count = uid.binder_call_count.wrapping_add(incremental_call_count);
        for stat in call_stats {
            let accounting = uid
                .binder_call_stats
                .entry(BinderCallKey {
                    binder_class: stat.binder_class,
                    transaction_code: stat.transaction_code,
                })
                .or_default();
            accounting.call_count = accounting
                .call_count
                .wrapping_add(stat.incremental_call_count);
            accounting.recorded_call_count = stat.recorded_call_count;
            accounting.recorded_cpu_time_micros = stat.cpu_time_micros;
        }
    }

    fn add_isolated_uid(
        &mut self, isolated_uid: i32, app_uid: i32, elapsed_ms: i64, uptime_ms: i64,
        cpu: &mut crate::native_battery_stats_device_idle::external_stats::CpuStatsCollector,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.isolated_uids.insert(isolated_uid, app_uid);
        self.isolated_uid_ref_counts.insert(isolated_uid, 1);
        let stats = self.uid_stats.entry(app_uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
        if stats.child_uids.contains_key(&isolated_uid) { return Ok(()); }
        let timestamp = self.clock.elapsed_realtime_millis();
        let profile = self.power_profile.as_ref().map(|profile| &*profile.profile);
        let count = if cpu.is_fast_cpu_times_reader() {
            Some(self.cpu_frequencies.count(cpu, profile)?)
        } else { None };
        let child = crate::native_battery_stats_device_idle::uid_process_state::ChildUid::new(
            self.on_battery_time_base.is_running(), timestamp, count)
            .map_err(|error| native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidData, error)))?;
        stats.child_uids.insert(isolated_uid, child);
        Ok(())
    }

    fn increment_isolated_uid_ref_count(&mut self, isolated_uid: i32) {
        let Some(ref_count) = self.isolated_uid_ref_counts.get_mut(&isolated_uid) else {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM,
                "BatteryStatsImpl",
                &format!(
                    "Attempted to increment ref count of untracked isolated uid ({isolated_uid})"
                ),
            );
            return;
        };
        if *ref_count <= 0 {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM,
                "BatteryStatsImpl",
                &format!(
                    "Attempted to increment ref count of untracked isolated uid ({isolated_uid})"
                ),
            );
            return;
        }
        *ref_count = ref_count.wrapping_add(1);
    }

    fn maybe_remove_isolated_uid(&mut self, isolated_uid: i32, elapsed_ms: i64,
        uptime_ms: i64) -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        let ref_count = self.isolated_uid_ref_counts.get(&isolated_uid).copied()
            .unwrap_or(0).wrapping_sub(1);
        if ref_count > 0 {
            self.isolated_uid_ref_counts.insert(isolated_uid, ref_count);
            return Ok(false);
        }
        if let Some(owner_uid) = self.isolated_uids.get(&isolated_uid).copied() {
            let uid = self.uid_stats.entry(owner_uid)
                .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
            uid.child_uids.remove(&isolated_uid);
            self.isolated_uids.remove(&isolated_uid);
            self.isolated_uid_ref_counts.remove(&isolated_uid);
        } else {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM, "BatteryStatsImpl",
                &format!("Attempted to remove untracked isolated uid ({isolated_uid})"));
        }
        // Kernel snapshots are not removed now. The original queue delay starts at the
        // caller's captured elapsed time, even for an untracked UID.
        self.pending_removed_uids.push_back((isolated_uid, elapsed_ms));
        Ok(true)
    }

    fn clear_pending_removed_uids(&mut self, cpu: &mut crate::native_battery_stats_device_idle::external_stats::CpuStatsCollector)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let cutoff = self.clock.elapsed_realtime_millis().wrapping_sub(self.constants._uid_remove_delay_ms);
        while self.pending_removed_uids.front().map_or(false, |(_, timestamp)| *timestamp < cutoff) {
            let (uid, _) = self.pending_removed_uids.pop_front().expect("same original queue head");
            cpu.remove_uid(uid)?;
        }
        Ok(())
    }

    fn update_cpu_times_for_all_uids(&mut self, cpu: &mut crate::native_battery_stats_device_idle::external_stats::CpuStatsCollector)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use crate::native_battery_stats_device_idle::uid_process_state::{ArrayCounter, PROC_STATE_TIME_COUNTER_STATE_COUNT,
            UID_PROCESS_STATE_NONEXISTENT, read_single_uid_frequencies};
        let native_failure = |message: String| native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, message));
        if !cpu.is_fast_cpu_times_reader() { return Ok(()); }
        let profile = self.power_profile.as_ref().map(|profile| &*profile.profile);
        if !self.cpu_frequencies.init_single_uid_reader(cpu, profile)? {
            return Ok(());
        }
        let count = cpu.frequency_uid_count();
        for index in (0..count).rev() {
            let uid = cpu.frequency_uid_at(index);
            let parent = self.map_uid(uid);
            let Some(stats) = self.uid_stats.get_mut(&parent) else { continue; };
            let process = stats.process_state.as_mut().ok_or_else(||
                native_failure("BatteryStats canonical Uid lacks process state".to_owned()))?;
            if process.state == UID_PROCESS_STATE_NONEXISTENT { continue; }
            let elapsed_ms = self.clock.elapsed_realtime_millis();
            let _uptime_ms = self.clock.uptime_millis();
            // Uid.ensureMultiStateCounters creates both original members in order. The
            // second getCpuFreqCount is still a live getter, not a synthesized dimension.
            if process.on_battery_frequency_times.is_none() {
                process.on_battery_frequency_times = Some(ArrayCounter::new(
                    PROC_STATE_TIME_COUNTER_STATE_COUNT,
                    self.cpu_frequencies.count(cpu, profile)?,
                    self.on_battery_time_base.is_running(), elapsed_ms).map_err(native_failure)?);
                process.screen_off_frequency_times = Some(ArrayCounter::new(
                    PROC_STATE_TIME_COUNTER_STATE_COUNT,
                    self.cpu_frequencies.count(cpu, profile)?,
                    self.on_battery_screen_off_time_base.is_running(), elapsed_ms).map_err(native_failure)?);
            }
            let on_battery = process.on_battery_frequency_times.as_ref().expect("original counter");
            let screen_off = process.screen_off_frequency_times.as_ref().expect("original counter");
            if uid == parent || native_framework::native_process_uid::is_sdk_sandbox_uid(uid) {
                if self.constants.record_usage_history {
                    return Err(native_failure("BatteryStats CPU usage history producer is not paired".to_owned()));
                }
                if let Some(values) = read_single_uid_frequencies(parent as u32)? {
                    on_battery.update(&values, elapsed_ms)?;
                }
                if let Some(values) = read_single_uid_frequencies(parent as u32)? {
                    screen_off.update(&values, elapsed_ms)?;
                }
            } else if let Some(child) = stats.child_uids.get(&uid) {
                if let Some(counter) = &child.frequencies {
                    if self.cpu_time_in_freq_container.is_none() {
                        let length = self.cpu_frequencies.count(cpu, profile)?;
                        let length = i32::try_from(length).map_err(|_| native_framework::native_throwable_sdk::out_of_memory_failure())?;
                        self.cpu_time_in_freq_container = Some(native_framework::native_long_array_multi_state_counter::LongArrayContainer::new(length)?);
                    }
                    let delta = self.cpu_time_in_freq_container.as_mut().expect("same original container");
                    if let Some(values) = read_single_uid_frequencies(uid as u32)? {
                        counter.update_delta(&values, elapsed_ms, delta)?;
                    }
                    on_battery.add_counts(delta)?;
                    if self.constants.record_usage_history {
                        return Err(native_failure("BatteryStats CPU usage history producer is not paired".to_owned()));
                    }
                    screen_off.add_counts(delta)?;
                }
            }
        }
        Ok(())
    }
}

struct InitialStepCalculator<'a>(&'a mut HistoryStepDetailsCalculatorImpl);

impl native_framework::native_battery_stats_history::StepDetailsCalculator for InitialStepCalculator<'_> {
    fn get_history_step_details(
        &mut self,
    ) -> native_framework::native_battery_stats_history::Result<
        Option<native_framework::native_battery_stats_history::HistoryStepDetails>,
    > {
        Err(native_framework::native_battery_stats_history::Error::Format(
            "BatteryStatsHistory constructor requested step details".to_owned(),
        ))
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}

pub(in crate::native_battery_stats_device_idle) enum ServiceEvent {
    ProcessAnr { owner: Arc<super::Inner>, name: String, uid: i32, elapsed_ms: i64, uptime_ms: i64 },
    ProcessCrash { owner: Arc<super::Inner>, name: String, uid: i32, elapsed_ms: i64, uptime_ms: i64 },
    Completion(Arc<CountDownLatch>),
    PowerSaveMode { owner: Arc<super::Inner>, enabled: bool, elapsed_ms: i64, uptime_ms: i64 },
    ServiceActivity { owner: Arc<super::Inner>, uid: i32, package: String, service: String,
        activity: crate::native_battery_stats_device_idle::uid_collections::ServiceActivity, elapsed_ms: i64, uptime_ms: i64 },
    ActivityUsage { owner: Arc<super::Inner>, uid: i32, resumed: bool,
        elapsed_ms: i64, uptime_ms: i64 },
    ForegroundTime { owner: Arc<super::Inner>, package: String, uid: i32,
        cpu_time_diff: i64, elapsed_ms: i64, uptime_ms: i64 },
    Alarm { owner: Arc<super::Inner>, event: super::AlarmHistoryEvent },
    WakeupAlarm { owner: Arc<super::Inner>, event: super::WakeupAlarmEvent },
    WakingAlarmBatch { elapsed_millis: i64, uids: Vec<i32> },
    UidProcessState {
        owner: Arc<super::Inner>,
        uid: i32,
        process_state: i32,
        elapsed_ms: i64,
        uptime_ms: i64,
    },
    VibratorOn { owner: Arc<super::Inner>, uid: i32, duration: i64, elapsed_ms: i64, uptime_ms: i64 },
    VibratorOff { owner: Arc<super::Inner>, uid: i32, elapsed_ms: i64, uptime_ms: i64 },
    Job { owner: Arc<super::Inner>, name: String, uid: i32,
        stop_reason: Option<i32>, elapsed_ms: i64, uptime_ms: i64 },
    Sync { owner: Arc<super::Inner>, name: String, uid: i32,
        start: bool, elapsed_ms: i64, uptime_ms: i64 },
    Wakelock { owner: Arc<super::Inner>, uid: i32, pid: i32, name: String,
        history_name: Option<String>, kind: i32, unimportant: Option<bool>,
        elapsed_ms: i64, uptime_ms: i64 },
    WakelockFromSource { owner: Arc<super::Inner>,
        source: Option<native_framework::native_power_manager_interface::WorkSource>, pid: i32, name: String,
        history_name: Option<String>, kind: i32, unimportant: Option<bool>,
        elapsed_ms: i64, uptime_ms: i64 },
    WakelockChangeFromSource { owner: Arc<super::Inner>,
        source: Option<native_framework::native_power_manager_interface::WorkSource>, pid: i32, name: String,
        history_name: Option<String>, kind: i32,
        new_source: Option<native_framework::native_power_manager_interface::WorkSource>, new_pid: i32,
        new_name: String, new_history_name: Option<String>, new_kind: i32,
        new_unimportant: bool, elapsed_ms: i64, uptime_ms: i64 },
    NetworkStatsEnabled { owner: Arc<super::Inner> },
    ScreenState { owner: Arc<super::Inner>, state: i32, elapsed_ms: i64, uptime_ms: i64, current_ms: i64 },
    ScreenBrightness { owner: Arc<super::Inner>, brightness: i32, elapsed_ms: i64, uptime_ms: i64 },
    UserActivity { owner: Arc<super::Inner>, uid: i32, event: i32, elapsed_ms: i64, uptime_ms: i64 },
    Interactive { owner: Arc<super::Inner>, interactive: bool, elapsed_ms: i64 },
    ScheduleWrite { owner: Arc<super::Inner> },
    SetBatteryState(BatteryStateUpdate),
    DeviceIdle { owner: Arc<super::Inner>, event: super::DeviceIdleEvent },
    BinderCallStats {
        work_source_uid: i32,
        incremental_call_count: i64,
        call_stats: Vec<BinderCallStat>,
        elapsed_realtime_millis: i64,
        uptime_millis: i64,
    },
    AddIsolatedUid {
        isolated_uid: i32,
        app_uid: i32,
        elapsed_ms: i64,
        uptime_ms: i64,
    },
    RemoveIsolatedUid {
        isolated_uid: i32,
        app_uid: i32,
    },
    IncrementIsolatedUidRefCount(i32),
}

pub(in crate::native_battery_stats_device_idle) enum WorkerEvent {
    Apply(BatteryStateUpdate),
    ApplyState(BatteryStateUpdate),
    SyncExternal(CpuSyncKind),
    SyncPending,
    Write,
    PostCpuUpdate,
}

pub(in crate::native_battery_stats_device_idle) struct BackgroundWriteTask {
    pub(in crate::native_battery_stats_device_idle) owner: Arc<super::Inner>,
}

pub(in crate::native_battery_stats_device_idle) enum ImplEvent {
    ReportResetStats(Arc<dyn super::BatteryStatsResetCallback>),
    ReportCharging(Arc<super::Inner>),
    DeferSetCharging(Arc<super::Inner>),
    ReportCpuUpdate(Arc<super::Inner>),
}

pub(in crate::native_battery_stats_device_idle) struct ImplDispatcher;

impl TypedEventDispatcher<ImplEvent> for ImplDispatcher {
    fn dispatch(&self, _: ImplEvent) {
        unreachable!("BatteryStatsImpl.MyHandler uses fallible dispatch")
    }

    fn try_dispatch(&self, event: ImplEvent)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        match event {
            ImplEvent::ReportCpuUpdate(owner) => {
                if let Some(callback) = &owner.reset_callback { callback.battery_needs_cpu_update()?; }
                Ok(())
            }
            ImplEvent::ReportResetStats(callback) => callback.battery_stats_reset()
                .map_err(|error| native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other, error))),
            ImplEvent::ReportCharging(owner) => {
                let Some(callback) = &owner.reset_callback else { return Ok(()); };
                let charging = lock(&owner.state).is_charging();
                let mut intent = native_framework::native_intent::Intent::with_action(if charging {
                    "android.os.action.CHARGING" } else { "android.os.action.DISCHARGING" });
                intent.flags |= native_framework::native_intent::FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT;
                callback.battery_send_broadcast(intent)
            }
            ImplEvent::DeferSetCharging(owner) => {
                let mut state = lock(&owner.state);
                if state.on_battery { return Ok(()); }
                if state.set_charging_locked(true, &owner)
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)? {
                    let uptime_ms = state.clock.uptime_millis();
                    let elapsed_ms = state.clock.elapsed_realtime_millis();
                    let BatteryStatsState { history, calculator, uid_stats, history_sync, .. } = &mut *state;
                    let mut access = calculator.for_history(uid_stats, history_sync,
                        Some(history_sync.platform_idle.as_ref()));
                    history.write_history_item(elapsed_ms, uptime_ms, &mut access)
                        .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?;
                }
                Ok(())
            }
        }
    }
}

pub(in crate::native_battery_stats_device_idle) struct BackgroundWriteDispatcher;

impl TypedEventDispatcher<BackgroundWriteTask> for BackgroundWriteDispatcher {
    fn dispatch(&self, _: BackgroundWriteTask) {
        unreachable!("BatteryStats BackgroundThread uses fallible dispatch")
    }

    fn try_dispatch(&self, task: BackgroundWriteTask)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let mut stats = lock(&task.owner.state);
        if let Err(error) = stats.write_sync_locked() {
            native_framework::native_log_wtf::wtf_stack(native_framework::native_log_wtf::SYSTEM, "BatteryStatsImpl",
                &format!("BatteryStats summary persistence failed: {error}"));
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(in crate::native_battery_stats_device_idle) struct ScreenSyncState {
    pub(in crate::native_battery_stats_device_idle) on_battery: bool,
    pub(in crate::native_battery_stats_device_idle) on_battery_screen_off: bool,
    pub(in crate::native_battery_stats_device_idle) state: i32,
    pub(in crate::native_battery_stats_device_idle) display_states: Vec<i32>,
}

pub(in crate::native_battery_stats_device_idle) struct ServiceDispatcher {
    pub owner: Weak<super::Inner>,
}

fn schedule_external_sync(owner: &Arc<super::Inner>,
    reason: &str, flags: u32, screen: Option<ScreenSyncState>)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    owner.external_stats.schedule_sync(owner, reason, flags, screen).map(|_| ())
}
#[derive(Debug)]
struct BatteryStatsCallbackError(String);

impl BatteryStatsCallbackError {
    fn into_callback_failure(self) -> native_framework::native_handler_runtime::CallbackFailure {
        native_framework::native_handler_runtime::CallbackFailure::new(self)
    }
}

impl std::fmt::Display for BatteryStatsCallbackError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Error for BatteryStatsCallbackError {}

impl TypedEventDispatcher<ServiceEvent> for ServiceDispatcher {
    fn dispatch(&self, _: ServiceEvent) {
        unreachable!("BatteryStats uses fallible Handler dispatch")
    }

    fn try_dispatch(
        &self,
        event: ServiceEvent,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        match event {
            ServiceEvent::Completion(latch) => { latch.count_down(); Ok(()) },
            ServiceEvent::PowerSaveMode { owner, enabled, elapsed_ms, uptime_ms } =>
                lock(&owner.state).note_power_save_mode_locked(enabled, elapsed_ms, uptime_ms)
                    .map_err(super::alarm_failure_into_callback),
            ServiceEvent::ServiceActivity { owner, uid, package, service, activity,
                elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_service_activity(uid, &package, &service,
                    activity, elapsed_ms, uptime_ms);
                Ok(())
            }
            ServiceEvent::ProcessAnr { owner, name, uid, elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_process_anr_locked(&name, uid, elapsed_ms, uptime_ms);
                Ok(())
            }
            ServiceEvent::ProcessCrash { owner, name, uid, elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_process_crash_locked(&name, uid, elapsed_ms, uptime_ms);
                Ok(())
            }
            ServiceEvent::ActivityUsage { owner, uid, resumed, elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_activity_usage_locked(uid, resumed, elapsed_ms, uptime_ms);
                Ok(())
            }
            ServiceEvent::ForegroundTime { owner, package, uid, cpu_time_diff,
                elapsed_ms, uptime_ms } => {
                // Preserve the original isOnBattery read before the mStats write interval;
                // an intervening battery transition does not retroactively change that test.
                if !lock(&owner.state).is_on_battery() { return Ok(()); }
                lock(&owner.state).add_foreground_time_locked(uid, &package,
                    cpu_time_diff, elapsed_ms, uptime_ms);
                Ok(())
            }
            ServiceEvent::Alarm { owner, event } => lock(&owner.state)
                .note_alarm_start_or_finish_locked(event)
                .map_err(super::alarm_failure_into_callback),
            ServiceEvent::WakeupAlarm { owner, event } => {
                lock(&owner.state).note_wakeup_alarm_locked(event);
                Ok(())
            }
            ServiceEvent::WakingAlarmBatch { elapsed_millis, uids } => {
                owner.cpu_wakeup_stats.get().expect("CpuWakeupStats constructed")
                    .note_waking_alarm_batch(elapsed_millis, &uids);
                Ok(())
            }
            ServiceEvent::UidProcessState {
                owner,
                uid,
                process_state,
                elapsed_ms,
                uptime_ms,
            } => {
                // The queued closure first updates CpuWakeupStats under its own monitor,
                // then enters BatteryStatsImpl's monitor for the UID state transition.
                owner
                    .cpu_wakeup_stats
                    .get()
                    .expect("CpuWakeupStats constructed")
                    .note_uid_process_state(uid, process_state);
                let mut stats = lock(&owner.state);
                let mut cpu = lock(&owner.cpu_stats);
                stats
                    .note_uid_process_state_locked(
                        uid,
                        process_state,
                        elapsed_ms,
                        uptime_ms,
                        &mut cpu,
                    )
            }
            ServiceEvent::VibratorOn { owner, uid, duration, elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_vibrator_on(uid, duration, elapsed_ms, uptime_ms);
                Ok(())
            }
            ServiceEvent::VibratorOff { owner, uid, elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_vibrator_off(uid, elapsed_ms, uptime_ms);
                Ok(())
            }
            ServiceEvent::Job { owner, name, uid, stop_reason, elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_job(&name, uid, stop_reason, elapsed_ms, uptime_ms)
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)
            }
            ServiceEvent::Sync { owner, name, uid, start, elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_sync(&name, uid, start, elapsed_ms, uptime_ms)
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)
            }
            ServiceEvent::Wakelock { owner, uid, pid, name, history_name, kind,
                unimportant, elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_wakelock(uid, pid, &name, history_name.as_deref(),
                    kind, unimportant, elapsed_ms, uptime_ms)
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)
            }
            ServiceEvent::WakelockFromSource { owner, source, pid, name, history_name,
                kind, unimportant, elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_wakelock_from_source(source.as_ref(), pid, &name,
                    history_name.as_deref(), kind, unimportant, elapsed_ms, uptime_ms)
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)
            }
            ServiceEvent::WakelockChangeFromSource { owner, source, pid, name, history_name,
                kind, new_source, new_pid, new_name, new_history_name, new_kind,
                new_unimportant, elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_change_wakelock_from_source(source.as_ref(), pid, &name,
                    history_name.as_deref(), kind, new_source.as_ref(), new_pid, &new_name,
                    new_history_name.as_deref(), new_kind, new_unimportant, elapsed_ms,
                    uptime_ms).map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)
            }
            ServiceEvent::NetworkStatsEnabled { owner } => {
                schedule_external_sync(&owner, "network-stats-enabled",
                    UPDATE_RADIO | UPDATE_WIFI, None)
            }
            ServiceEvent::ScreenState { owner, state, elapsed_ms, uptime_ms, current_ms } => {
                let snapshot = {
                    let mut stats = lock(&owner.state);
                    stats.note_screen_state(0, state, elapsed_ms, uptime_ms, current_ms)
                        .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)?;
                    stats.screen_sync_snapshot()
                };
                schedule_external_sync(&owner, "screen-state",
                    UPDATE_CPU | UPDATE_DISPLAY, Some(snapshot))
            }
            ServiceEvent::ScreenBrightness { owner, brightness, elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_screen_brightness(0, brightness, elapsed_ms, uptime_ms)
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)
            }
            ServiceEvent::UserActivity { owner, uid, event, elapsed_ms, uptime_ms } => {
                lock(&owner.state).note_user_activity(uid, event, elapsed_ms, uptime_ms);
                Ok(())
            }
            ServiceEvent::Interactive { owner, interactive, elapsed_ms } => {
                lock(&owner.state).note_interactive(interactive, elapsed_ms);
                Ok(())
            }
            ServiceEvent::ScheduleWrite { owner } =>
                owner.external_stats.schedule_write(&owner).map(|_| ()),
            ServiceEvent::SetBatteryState(update) =>
                owner.external_stats.schedule_runnable(&owner, WorkerEvent::Apply(update)),
            ServiceEvent::DeviceIdle { owner, event } => owner
                .record_device_idle(event)
                .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed),
            ServiceEvent::BinderCallStats {
                work_source_uid,
                incremental_call_count,
                call_stats,
                elapsed_realtime_millis,
                uptime_millis,
            } => {
                lock(&owner.state).note_binder_call_stats(
                    work_source_uid,
                    incremental_call_count,
                    call_stats,
                    elapsed_realtime_millis,
                    uptime_millis,
                );
                Ok(())
            }
            ServiceEvent::AddIsolatedUid {
                isolated_uid,
                app_uid,
                elapsed_ms,
                uptime_ms,
            } => {
                lock(&owner.state).add_isolated_uid(
                    isolated_uid, app_uid, elapsed_ms, uptime_ms, &mut lock(&owner.cpu_stats),
                )?;
                Ok(())
            }
            ServiceEvent::RemoveIsolatedUid {
                isolated_uid,
                app_uid,
            } => {
                if lock(&owner.state).isolated_uids.get(&isolated_uid) != Some(&app_uid) {
                    return Ok(());
                }
                owner.external_stats.schedule_remove_uid(&owner, isolated_uid).map(|_| ())
            }
            ServiceEvent::IncrementIsolatedUidRefCount(isolated_uid) => {
                lock(&owner.state).increment_isolated_uid_ref_count(isolated_uid);
                Ok(())
            }
        }
    }
}

pub(in crate::native_battery_stats_device_idle) struct WorkerDispatcher;

impl WorkerDispatcher {
    pub(in crate::native_battery_stats_device_idle) fn dispatch(owner: &Arc<super::Inner>, event: WorkerEvent)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        match event {
            WorkerEvent::Apply(update) => {
                let sync_before = {
                    let state = lock(&owner.state);
                    state.on_battery != (update.plug_type == 0 && update.status != 1)
                };
                if sync_before {
                    schedule_external_sync(owner, "battery-state", UPDATE_ALL, None)?;
                    return owner.external_stats.schedule_runnable(owner, WorkerEvent::ApplyState(update));
                }
                Self::apply_state(owner, update)
            }
            WorkerEvent::ApplyState(update) => Self::apply_state(owner, update),
            WorkerEvent::SyncExternal(kind) => {
                let (reason, flags) = match kind {
                    CpuSyncKind::Wakelock => ("wakelock-change", UPDATE_CPU),
                    CpuSyncKind::BatteryLevel => ("battery-level", UPDATE_ALL),
                    CpuSyncKind::ProcessState(flags) => ("procstate-change", flags),
                };
                schedule_external_sync(owner, reason, flags, None)?;
                if matches!(kind, CpuSyncKind::Wakelock) {
                    // Original delayed task separately submits this callback AFTER scheduleSync.
                    owner.external_stats.schedule_runnable(owner, WorkerEvent::PostCpuUpdate)?;
                }
                Ok(())
            }
            WorkerEvent::PostCpuUpdate => {
                if let Some(handler) = &owner.impl_events {
                    match handler.send(ImplEvent::ReportCpuUpdate(owner.clone()),
                        MessageOptions { what: 1, ..MessageOptions::default() }) {
                        Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => (),
                        Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => return Err(error),
                        Err(error) => return Err(native_framework::native_handler_runtime::CallbackFailure::new(error)),
                    }
                }
                Ok(())
            }
            WorkerEvent::SyncPending => {
                // Snapshot and cancel are OUTSIDE the original try/catch(Exception). A
                // failure here, or an Error below, is FutureTask.setException, not Looper exit.
                let pending = owner.external_stats.take_sync()?;
                let collected = (|| {
                    collect_external_stats(owner, &pending.reason, pending.flags,
                        pending.screen_snapshot.as_ref())?;
                    if pending.flags & UPDATE_CPU != 0 {
                        let mut state = lock(&owner.state);
                        state.update_cpu_times_for_all_uids(&mut lock(&owner.cpu_stats))?;
                    }
                    let mut state = lock(&owner.state);
                    for uid in &pending.uids_to_remove {
                        crate::native_battery_stats_device_idle::uid_process_state::log_isolated_uid_removed(*uid);
                        let elapsed_ms = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
                        let uptime_ms = native_framework::native_handler_runtime::uptime_millis() as i64;
                        state.maybe_remove_isolated_uid(*uid, elapsed_ms, uptime_ms)?;
                    }
                    state.clear_pending_removed_uids(&mut lock(&owner.cpu_stats))?;
                    Ok::<(), native_framework::native_handler_runtime::CallbackFailure>(())
                })();
                if let Err(error) = collected {
                    let caught = native_framework::native_throwable_sdk::borrowed_readout(&error)
                        .map_or(false, |readout| !readout.context.is_null()
                            && !readout.operations.java_error && !readout.operations.thread_death
                            && (readout.operations.runtime_exception || readout.operations.unknown_host
                                || readout.operations.dead_system
                                || native_framework::native_binder_death::is_remote_callback_failure(&error)));
                    // Unavailable Native producer facts never become a guessed Java Exception.
                    if !caught { return Err(error); }
                    let original = error.uncaught().ok_or_else(|| error.clone())?;
                    unsafe { native_framework::native_log_wtf::wtf_exception(
                        native_framework::native_log_wtf::SYSTEM, "BatteryExternalStatsWorker",
                        "Error updating external stats: ",
                        native_framework::native_log_wtf::Cause {
                            context: original.error.payload, release: original.error.destroy,
                            describe: original.error.describe, print_stack: original.print_stack,
                            readout: original.readout,
                        }) }.map_err(|failure| failure.into_callback_failure())?;
                }
                // Original timestamp follows successful collection OR a caught Exception,
                // but is skipped after an uncaught Error or a throwing wtf.
                owner.external_stats.finish_collection(pending.flags);
                Ok(())
            }
            WorkerEvent::Write => {
                let stats = lock(&owner.state);
                let handler = owner.background_write_events.as_ref().ok_or_else(||
                    native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::BrokenPipe, "BatteryStats BackgroundThread Handler is not published")))?;
                let options = stats.prepare_async_write();
                match handler.send(BackgroundWriteTask { owner: owner.clone() }, options) {
                    Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
                    Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
                    Err(error) => Err(native_framework::native_handler_runtime::CallbackFailure::new(error)),
                }
            }
        }
    }
    fn apply_state(owner: &Arc<super::Inner>, update: BatteryStateUpdate)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let transition = lock(&owner.state).apply(update, owner)
            .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)?;
        if let Some(plugged_in) = transition { super::post_long_plug_alarm_action(owner, plugged_in); }
        Ok(())
    }
}

fn collect_cpu_deltas(owner: &super::Inner, state: &mut BatteryStatsState)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    // updateCpuTimeLocked retries mCpuFreqs before refreshing UserInfoProvider. This is
    // the same Impl field used by process transitions and v212 restore, not reader state.
    if let Some(profile) = &state.power_profile {
        state.cpu_frequencies.refresh_if_absent(&mut lock(&owner.cpu_stats), &profile.profile)?;
    }
    let user_ids = if state.on_battery {
        owner.user_info.user_ids()
            .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)?
            .map(|ids| ids.into_iter().collect::<BTreeSet<_>>())
    } else {
        // The original plugged-in branch only advances the CPU reader snapshots.
        None
    };
    let mut cpu = lock(&owner.cpu_stats);
    if !state.on_battery {
        // Original plugged-in attribution boundary: only advance the readers, without
        // constructing Uids or updating their libbattery cumulative counters.
        cpu.user_sys.read_delta(None)?;
        cpu.frequency.read_delta(None)?;
        if cpu.track_active_cluster_time {
            cpu.active.read_delta(None)?;
            cpu.cluster.read_delta(None)?;
        }
        return Ok(());
    }
    // Each original reader samples its own pre-read clocks. Commit to the same Uid
    // synchronously inside its callback: a later row/reader failure preserves this prefix.
    let uptime_ms = state.clock.uptime_millis();
    let elapsed_ms = state.clock.elapsed_realtime_millis();
    cpu.user_sys.read_delta(Some(&mut |uid, times| {
        let (user, system) = { let times = times.lock().unwrap_or_else(|e| e.into_inner());
            (times[0] as u64, times[1] as u64) };
        let uid = state.map_uid(uid);
        if !cpu_uid_is_valid(uid, user_ids.as_ref()) { return Ok(()); }
        let stats = state.uid_stats.entry(uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
        stats.cpu.user_time_us = stats.cpu.user_time_us.wrapping_add(user);
        stats.cpu.system_time_us = stats.cpu.system_time_us.wrapping_add(system);
        Ok(())
    }))?;
    let uptime_ms = state.clock.uptime_millis();
    let elapsed_ms = state.clock.elapsed_realtime_millis();
    cpu.frequency.read_delta(Some(&mut |uid, times| {
        let uid = state.map_uid(uid);
        if !cpu_uid_is_valid(uid, user_ids.as_ref()) { return Ok(()); }
        let values: Vec<u64> = times.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|time| *time as u64).collect();
        let stats = state.uid_stats.entry(uid)
            .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
        let counter = stats.cpu.frequency_times_ms
            .get_or_insert_with(crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounterArray::default);
        if counter.len() != values.len() {
            *counter = crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounterArray::default();
        }
        counter.add_counts(&values).map_err(cpu_counter_failure)?;
        Ok(())
    }))?;
    if cpu.track_active_cluster_time {
        let uptime_ms = state.clock.uptime_millis();
        let elapsed_ms = state.clock.elapsed_realtime_millis();
        cpu.active.read_absolute(&mut |uid, current| {
            let parent = state.map_uid(uid);
            // AOSP checks isolation on the mapped parent, but user existence on the
            // original UID. Child cumulative samples are never merged before update.
            if native_framework::native_process_uid::is_isolated_uid(parent)
                || !cpu_user_exists(uid, user_ids.as_ref()) { return Ok(()); }
            let stats = state.uid_stats.entry(parent)
                .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
            if parent == uid {
                let process = stats.process_state.as_mut().ok_or_else(|| cpu_counter_failure(
                    "BatteryStats canonical Uid lacks process state".to_owned()))?;
                process.cpu_active_counter(&state.on_battery_time_base, state.clock.as_ref())?
                    .update_value(current, elapsed_ms)?;
            } else if let Some(child) = stats.child_uids.get(&uid) {
                let delta = child.active.update_value(current, elapsed_ms)?;
                let process = stats.process_state.as_mut().ok_or_else(|| cpu_counter_failure(
                    "BatteryStats canonical Uid lacks process state".to_owned()))?;
                process.cpu_active_counter(&state.on_battery_time_base, state.clock.as_ref())?
                    .increment_value(delta, elapsed_ms)?;
            }
            Ok(())
        })?;
        let uptime_ms = state.clock.uptime_millis();
        let elapsed_ms = state.clock.elapsed_realtime_millis();
        cpu.cluster.read_delta(Some(&mut |uid, times| {
            let uid = state.map_uid(uid);
            if !cpu_uid_is_valid(uid, user_ids.as_ref()) { return Ok(()); }
            let values: Vec<u64> = times.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|time| *time as u64).collect();
            let stats = state.uid_stats.entry(uid)
                .or_insert_with(|| Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
            stats.cpu.cluster_times_ms.add_counts(&values).map_err(cpu_counter_failure)
        }))?;
    }
    Ok(())
}

/// AppProfiler's ProcessCpuThread entry point. The producer already owns the AMS tracker
/// monitor; this call only enters BatteryStats' existing service lock/state and advances the
/// same kernel UID collector used by the external-stats worker.
fn collect_external_stats(
    owner: &super::Inner,
    reason: &str,
    update_flags: u32,
    screen_snapshot: Option<&ScreenSyncState>,
) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    let _worker_lock = owner.external_stats.enter_worker_lock();
    let energy_query = owner.external_stats.begin_energy_query(update_flags);
    let mut rail_updated = false;
    if update_flags & UPDATE_WIFI != 0 {
        if let Some(wifi) = owner.external_stats.wifi_manager() {
            if wifi.is_enhanced_power_reporting_supported()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
                // A nonnull callback Parcelable invokes WifiActivityEnergyInfo.CREATOR, whose
                // energy computation must use the one shared PowerProfile owner. Until that
                // producer is paired we cannot enqueue a listener and silently drop its data.
                return Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "WifiActivityEnergyInfo PowerProfile CREATOR is not paired",
                )));
            }
        }
        lock(&owner.state).update_rail_stats();
        rail_updated = true;
    }
    if update_flags & UPDATE_BT != 0 {
        // Original worker queries the Framework default adapter here on every BT
        // collection; null has no receiver and no wait. The Framework owner resolves
        // actual process attribution, initializer/registerer and ServiceManager in order.
        if native_framework::bluetooth_has_default_adapter()? {
            return Err(native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "Bluetooth controller activity request is not paired")));
        }
    }
    if update_flags & UPDATE_RADIO != 0 {
        if let Some(telephony) = owner.external_stats.telephony_manager() {
            // The currently paired Telephony path invokes this direct-executor error callback
            // synchronously when its real phone service is null. This is the original
            // CompletableFuture.complete(null), not completeExceptionally or modem data.
            telephony.request_modem_activity_info_direct(|error| {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "BatteryExternalStatsWorker", &format!("error reading modem stats:{error}"));
                Ok(())
            }).map_err(|error| match error {
                native_framework::native_telephony_manager_current_path::ModemActivityRequestError::Callback(
                    failure) => failure,
                native_framework::native_telephony_manager_current_path::ModemActivityRequestError::Phone(
                    status) => native_framework::native_binder_death::failure::status_to_callback_failure(status),
                other => native_framework::native_handler_runtime::CallbackFailure::new(other),
            })?;
        }
        if !rail_updated { lock(&owner.state).update_rail_stats(); }
    }
    // Original UPDATE_RPM point follows controller requests and rail reads, under the
    // same mWorkerLock but outside mStats. A previous snapshot is not sampled earlier
    // by the submitting Handler or before getDefaultAdapter.
    let rpm_now = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
    let rpm_stats = (update_flags & UPDATE_RPM != 0
        && lock(&owner.state).should_fill_low_power_stats(rpm_now))
        .then(|| owner.platform_idle.fill_low_power_stats());
    let voltage_mv = lock(&owner.state).battery_voltage_mv();
    let energy = owner.external_stats.finish_energy_query(energy_query, voltage_mv);
    let elapsed_realtime_millis = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
    let uptime_millis = native_framework::native_handler_runtime::uptime_millis() as i64;
    let mut state = lock(&owner.state);
    if let Some(snapshot) = screen_snapshot {
        // Keep the worker's request-time snapshot separate from the live display state.
        // Display energy attribution is still pending, but it must not read a later state.
        state.apply_external_screen_snapshot(snapshot);
    }
    state
        .record_external_stats_collection(reason, elapsed_realtime_millis, uptime_millis)
        .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)?;
    if update_flags & UPDATE_CPU != 0 {
        collect_cpu_deltas(owner, &mut state)?;
    }
    if update_flags & UPDATE_ALL == UPDATE_ALL {
        state.update_kernel_stats()?;
    }
    if let Some(rpm_stats) = rpm_stats {
        state.update_rpm_stats(rpm_stats, rpm_now);
    }
    if let Some(energy) = energy {
        state
            .apply_energy_consumer_delta(energy, update_flags)
            .map_err(|error| {
                native_framework::native_handler_runtime::CallbackFailure::new(BatteryStatsCallbackError(error))
            })?;
    }
    if update_flags & UPDATE_ALL == UPDATE_ALL {
        state.ignore_next_external_stats = false;
    }
    Ok(())
}

fn cpu_user_exists(uid: i32, user_ids: Option<&BTreeSet<i32>>) -> bool {
    user_ids.map_or(true, |ids| ids.contains(&(uid / 100_000)))
}
fn cpu_uid_is_valid(uid: i32, user_ids: Option<&BTreeSet<i32>>) -> bool {
    !native_framework::native_process_uid::is_isolated_uid(uid) && cpu_user_exists(uid, user_ids)
}
fn cpu_counter_failure(message: String) -> native_framework::native_handler_runtime::CallbackFailure {
    native_framework::native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}

pub(in crate::native_battery_stats_device_idle) fn start_service_thread() -> Result<(HandlerThread, Handler), String> {
    let service = HandlerThread::start("batterystats-handler", THREAD_PRIORITY_DEFAULT)
        .map_err(|error| format!("BatteryStats HandlerThread start failed: {error}"))?;
    let handler = service.create_handler(false, false);
    Ok((service, handler))
}
