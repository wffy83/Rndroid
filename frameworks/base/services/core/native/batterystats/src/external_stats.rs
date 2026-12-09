// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryExternalStatsWorker inputs owned by the one BatteryStatsImpl state.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_log_output::{error, warning, SYSTEM};
#[cfg(native_services_image)]
use crate::power_stats_service::queries as power_stats;
#[cfg(not(native_services_image))]
use native_power_stats_queries as power_stats;
use power_stats::{
    EnergyConsumer, EnergyConsumerAttribution, EnergyConsumerResult, PowerEntity, PowerStatsInternal,
    Query, StateResidencyResult,
};
use native_framework::GetError;
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void, CStr};
use std::sync::{Arc, Mutex};
use native_monitor_client::Monitor;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextTelephonyManager,
    NativeContextWifiManager};
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_battery_stats_device_idle::worker_executor::{WorkerExecutor, WorkerFuture};
use crate::native_battery_stats_device_idle::battery_state::{CpuSyncKind, WorkerEvent};

fn power_stats_wait_failure(error: GetError) -> &'static str {
    match error {
        GetError::Interrupted => "java.lang.InterruptedException waiting for PowerStatsInternal future",
        GetError::Timeout => "java.util.concurrent.TimeoutException waiting for PowerStatsInternal future",
    }
}

const TAG: &str = "BatteryStatsImpl";
const POWER_STATS_QUERY_TIMEOUT_MILLIS: i64 = 2_000;
const MAX_LOW_POWER_STATS_SIZE: usize = 32_768;
const EMPTY_LOW_POWER_STATS: &str = "Empty";
// BatteryStatsImpl.ExternalStatsSync flag values. Process-state transitions combine WIFI,
// RADIO and BT, so these bits must retain their original identities across worker callbacks.
const UPDATE_ALL: u32 = 0x7f;
const UPDATE_CPU: u32 = 1 << 0;
const UPDATE_WIFI: u32 = 1 << 1;
const UPDATE_RADIO: u32 = 1 << 2;
const UPDATE_BT: u32 = 1 << 3;
const UPDATE_DISPLAY: u32 = 1 << 5;
const UPDATE_CAMERA: u32 = 1 << 6;
const ENERGY_CONSUMER_OTHER: i32 = 0;
const ENERGY_CONSUMER_BLUETOOTH: i32 = 1;
const ENERGY_CONSUMER_CPU_CLUSTER: i32 = 2;
const ENERGY_CONSUMER_DISPLAY: i32 = 3;
const ENERGY_CONSUMER_GNSS: i32 = 4;
const ENERGY_CONSUMER_MOBILE_RADIO: i32 = 5;
const ENERGY_CONSUMER_WIFI: i32 = 6;
const ENERGY_CONSUMER_CAMERA: i32 = 7;
const STANDARD_BUCKET_COUNT: usize = 10;
const POWER_BUCKET_SCREEN_ON: usize = 0;
const POWER_BUCKET_SCREEN_DOZE: usize = 1;
const POWER_BUCKET_SCREEN_OTHER: usize = 2;
const POWER_BUCKET_CPU: usize = 3;
const POWER_BUCKET_WIFI: usize = 4;
const POWER_BUCKET_BLUETOOTH: usize = 5;
const POWER_BUCKET_GNSS: usize = 6;
const POWER_BUCKET_MOBILE_RADIO: usize = 7;
const POWER_BUCKET_CAMERA: usize = 8;
const POWER_BUCKET_PHONE: usize = 9;
const POWER_DATA_UNAVAILABLE: i64 = -1;
const WIFI_SUBSYSTEM: &str = "wifi";
const CELLULAR_SUBSYSTEM: &str = "cellular";

#[repr(C)]
struct NativeRailEnergy {
    index: u32,
    rail_name: *const c_char,
    subsystem_name: *const c_char,
    timestamp_since_boot_ms: i64,
    energy_used_since_boot_uws: i64,
}

extern "C" {
    fn native_battery_stats_collect_rail_energy(
        context: *mut c_void,
        output: unsafe extern "C" fn(*mut c_void, bool, *const NativeRailEnergy, usize),
    );
}

struct RailInfoData {
    _rail_name: String,
    _subsystem_name: String,
    timestamp_since_boot_ms: i64,
    energy_used_since_boot_uws: i64,
}

/// BatteryStatsImpl's one temporary RailStats owner. Availability is deliberately sticky: once
/// the original owner marks the HAL unavailable, later updateRailStatsLocked calls return before
/// probing it again.
pub(in crate::native_battery_stats_device_idle) struct RailStats {
    rail_info: BTreeMap<u32, RailInfoData>,
    _cellular_total_energy_used_uws: i64,
    _wifi_total_energy_used_uws: i64,
    available: bool,
}

impl RailStats {
    pub(in crate::native_battery_stats_device_idle) fn new() -> Self {
        Self {
            rail_info: BTreeMap::new(),
            _cellular_total_energy_used_uws: 0,
            _wifi_total_energy_used_uws: 0,
            available: true,
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn update(&mut self) {
        if !self.available {
            return;
        }
        unsafe {
            native_battery_stats_collect_rail_energy(
                (self as *mut Self).cast(),
                collect_rail_energy_result,
            )
        };
    }

    pub(in crate::native_battery_stats_device_idle) fn reset_totals(&mut self) {
        self._cellular_total_energy_used_uws = 0;
        self._wifi_total_energy_used_uws = 0;
    }

    fn update_rail_data(
        &mut self,
        index: u32,
        rail_name: String,
        subsystem_name: String,
        timestamp_since_boot_ms: i64,
        energy_used_since_boot_uws: i64,
    ) {
        if subsystem_name != WIFI_SUBSYSTEM && subsystem_name != CELLULAR_SUBSYSTEM {
            return;
        }
        let energy_delta = if let Some(node) = self.rail_info.get_mut(&index) {
            let time_delta = timestamp_since_boot_ms.wrapping_sub(node.timestamp_since_boot_ms);
            let mut energy_delta =
                energy_used_since_boot_uws.wrapping_sub(node.energy_used_since_boot_uws);
            if time_delta < 0 || energy_delta < 0 {
                energy_delta = node.energy_used_since_boot_uws;
            }
            node.timestamp_since_boot_ms = timestamp_since_boot_ms;
            node.energy_used_since_boot_uws = energy_used_since_boot_uws;
            energy_delta
        } else {
            self.rail_info.insert(
                index,
                RailInfoData {
                    _rail_name: rail_name,
                    _subsystem_name: subsystem_name.clone(),
                    timestamp_since_boot_ms,
                    energy_used_since_boot_uws,
                },
            );
            energy_used_since_boot_uws
        };
        if subsystem_name == WIFI_SUBSYSTEM {
            self._wifi_total_energy_used_uws =
                self._wifi_total_energy_used_uws.wrapping_add(energy_delta);
        } else {
            self._cellular_total_energy_used_uws = self
                ._cellular_total_energy_used_uws
                .wrapping_add(energy_delta);
        }
    }
}

unsafe extern "C" fn collect_rail_energy_result(
    context: *mut c_void,
    unavailable: bool,
    values: *const NativeRailEnergy,
    count: usize,
) {
    let rail_stats = &mut *context.cast::<RailStats>();
    if unavailable {
        rail_stats.available = false;
        return;
    }
    let values = if count == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(values, count)
    };
    for value in values {
        let rail_name = CStr::from_ptr(value.rail_name)
            .to_string_lossy()
            .into_owned();
        let subsystem_name = CStr::from_ptr(value.subsystem_name)
            .to_string_lossy()
            .into_owned();
        rail_stats.update_rail_data(
            value.index,
            rail_name,
            subsystem_name,
            value.timestamp_since_boot_ms,
            value.energy_used_since_boot_uws,
        );
    }
}

pub(in crate::native_battery_stats_device_idle) use native_framework::native_energy_consumer_stats::EnergyConsumerConfig;

#[derive(Default)]
pub(in crate::native_battery_stats_device_idle) struct EnergyConsumerDelta {
    pub(in crate::native_battery_stats_device_idle) bluetooth_charge_uc: i64,
    pub(in crate::native_battery_stats_device_idle) cpu_cluster_charge_uc: Option<Vec<i64>>,
    pub(in crate::native_battery_stats_device_idle) display_charge_uc: Option<Vec<i64>>,
    pub(in crate::native_battery_stats_device_idle) gnss_charge_uc: i64,
    pub(in crate::native_battery_stats_device_idle) mobile_radio_charge_uc: i64,
    pub(in crate::native_battery_stats_device_idle) wifi_charge_uc: i64,
    pub(in crate::native_battery_stats_device_idle) camera_charge_uc: i64,
    pub(in crate::native_battery_stats_device_idle) other_total_charge_uc: Option<Vec<i64>>,
    pub(in crate::native_battery_stats_device_idle) other_uid_charges_uc: Option<Vec<Option<BTreeMap<i32, i64>>>>,
}

impl EnergyConsumerDelta {
    fn unavailable() -> Self {
        Self {
            bluetooth_charge_uc: POWER_DATA_UNAVAILABLE,
            cpu_cluster_charge_uc: None,
            display_charge_uc: None,
            gnss_charge_uc: POWER_DATA_UNAVAILABLE,
            mobile_radio_charge_uc: POWER_DATA_UNAVAILABLE,
            wifi_charge_uc: POWER_DATA_UNAVAILABLE,
            camera_charge_uc: POWER_DATA_UNAVAILABLE,
            other_total_charge_uc: None,
            other_uid_charges_uc: None,
        }
    }
}

struct EnergyConsumerSnapshot {
    consumers: BTreeMap<i32, EnergyConsumer>,
    energy_snapshots: BTreeMap<i32, i64>,
    voltage_snapshots: BTreeMap<i32, i32>,
    attribution_snapshots: BTreeMap<i32, BTreeMap<i32, i64>>,
    cpu_cluster_ordinals: usize,
    display_ordinals: usize,
    other_ordinals: usize,
}

impl EnergyConsumerSnapshot {
    fn new(consumers: BTreeMap<i32, EnergyConsumer>) -> Self {
        let count = |consumer_type| {
            consumers
                .values()
                .filter(|consumer| i32::from(consumer.r#type.0) == consumer_type)
                .count()
        };
        Self {
            cpu_cluster_ordinals: count(ENERGY_CONSUMER_CPU_CLUSTER),
            display_ordinals: count(ENERGY_CONSUMER_DISPLAY),
            other_ordinals: count(ENERGY_CONSUMER_OTHER),
            consumers,
            energy_snapshots: BTreeMap::new(),
            voltage_snapshots: BTreeMap::new(),
            attribution_snapshots: BTreeMap::new(),
        }
    }

    fn config(&self) -> EnergyConsumerConfig {
        let mut supported = [false; STANDARD_BUCKET_COUNT];
        for consumer in self.consumers.values() {
            match i32::from(consumer.r#type.0) {
                ENERGY_CONSUMER_BLUETOOTH => supported[POWER_BUCKET_BLUETOOTH] = true,
                ENERGY_CONSUMER_CPU_CLUSTER => supported[POWER_BUCKET_CPU] = true,
                ENERGY_CONSUMER_DISPLAY => {
                    supported[POWER_BUCKET_SCREEN_ON] = true;
                    supported[POWER_BUCKET_SCREEN_DOZE] = true;
                    supported[POWER_BUCKET_SCREEN_OTHER] = true;
                }
                ENERGY_CONSUMER_GNSS => supported[POWER_BUCKET_GNSS] = true,
                ENERGY_CONSUMER_MOBILE_RADIO => {
                    supported[POWER_BUCKET_MOBILE_RADIO] = true;
                    supported[POWER_BUCKET_PHONE] = true;
                }
                ENERGY_CONSUMER_WIFI => supported[POWER_BUCKET_WIFI] = true,
                ENERGY_CONSUMER_CAMERA => supported[POWER_BUCKET_CAMERA] = true,
                _ => {}
            }
        }
        let custom_bucket_names: Vec<Option<Vec<u16>>> = self
            .consumers
            .values()
            .filter(|consumer| i32::from(consumer.r#type.0) == ENERGY_CONSUMER_OTHER)
            .map(|consumer| Some(sanitize_custom_bucket_name(&consumer.name)
                .to_utf16_vec()))
            .collect();
        let mut supported_multi_state_buckets =
            vec![false; STANDARD_BUCKET_COUNT + custom_bucket_names.len()];
        for bucket in [POWER_BUCKET_CPU, POWER_BUCKET_WIFI, POWER_BUCKET_BLUETOOTH,
            POWER_BUCKET_MOBILE_RADIO] {
            supported_multi_state_buckets[bucket] = supported[bucket];
        }
        EnergyConsumerConfig {
            supported_standard_buckets: supported.to_vec(),
            custom_bucket_names,
            supported_multi_state_buckets,
            state_names: ["unspecified", "fg", "bg", "fgs", "cached"]
                .into_iter().map(|name| Some(name.to_utf16_vec())).collect(),
        }
    }

    fn update_and_get_delta(
        &mut self,
        results: &[EnergyConsumerResult],
        voltage_mv: i32,
    ) -> Option<EnergyConsumerDelta> {
        if results.is_empty() {
            return None;
        }
        if voltage_mv <= 0 {
            native_framework::native_log_wtf::wtf_stack(
                SYSTEM,
                "EnergyConsumerSnapshot",
                &format!(
                    "Unexpected battery voltage ({voltage_mv} mV) when taking energy consumer snapshot"
                ),
            );
            return None;
        }
        let mut output = EnergyConsumerDelta::unavailable();
        for result in results {
            let Some(consumer) = self.consumers.get(&result.id) else {
                error(
                    SYSTEM,
                    "EnergyConsumerSnapshot",
                    &format!("updateAndGetDelta given invalid consumerId {}", result.id),
                );
                continue;
            };
            let old_energy_uj = self
                .energy_snapshots
                .insert(result.id, result.energyUWs)
                .unwrap_or(POWER_DATA_UNAVAILABLE);
            let old_voltage_mv = self
                .voltage_snapshots
                .insert(result.id, voltage_mv)
                .unwrap_or(0);
            let average_voltage_mv = old_voltage_mv.wrapping_add(voltage_mv).wrapping_add(1) / 2;
            let other_uid_charges = Self::update_other_attribution(
                &mut self.attribution_snapshots,
                result.id,
                i32::from(consumer.r#type.0),
                &result.attribution,
                average_voltage_mv,
                &consumer.name,
            );
            if old_energy_uj < 0 || result.energyUWs == old_energy_uj {
                continue;
            }
            let delta_uj = result.energyUWs.wrapping_sub(old_energy_uj);
            if delta_uj < 0 || old_voltage_mv <= 0 {
                error(
                    SYSTEM,
                    "EnergyConsumerSnapshot",
                    &format!(
                        "Bad data! EnergyConsumer {}: new energy ({}) < old energy ({}), new voltage ({}), old voltage ({}). Skipping.",
                        consumer.name, result.energyUWs, old_energy_uj, voltage_mv, old_voltage_mv
                    ),
                );
                continue;
            }
            let charge_uc = calculate_charge_consumed_uc(delta_uj, average_voltage_mv);
            let ordinal = match usize::try_from(consumer.ordinal) {
                Ok(ordinal) => ordinal,
                Err(_) => {
                    warning(
                        SYSTEM,
                        "EnergyConsumerSnapshot",
                        &format!(
                            "Ignoring consumer {} with negative ordinal {}",
                            consumer.name, consumer.ordinal
                        ),
                    );
                    continue;
                }
            };
            match i32::from(consumer.r#type.0) {
                ENERGY_CONSUMER_BLUETOOTH => output.bluetooth_charge_uc = charge_uc,
                ENERGY_CONSUMER_CPU_CLUSTER => set_ordinal(
                    &mut output.cpu_cluster_charge_uc,
                    self.cpu_cluster_ordinals,
                    ordinal,
                    charge_uc,
                    consumer,
                ),
                ENERGY_CONSUMER_DISPLAY => set_ordinal(
                    &mut output.display_charge_uc,
                    self.display_ordinals,
                    ordinal,
                    charge_uc,
                    consumer,
                ),
                ENERGY_CONSUMER_GNSS => output.gnss_charge_uc = charge_uc,
                ENERGY_CONSUMER_MOBILE_RADIO => output.mobile_radio_charge_uc = charge_uc,
                ENERGY_CONSUMER_WIFI => output.wifi_charge_uc = charge_uc,
                ENERGY_CONSUMER_CAMERA => output.camera_charge_uc = charge_uc,
                ENERGY_CONSUMER_OTHER => {
                    if output.other_total_charge_uc.is_none() {
                        output.other_total_charge_uc = Some(vec![0; self.other_ordinals]);
                        output.other_uid_charges_uc =
                            Some((0..self.other_ordinals).map(|_| None).collect());
                    }
                    if ordinal >= self.other_ordinals {
                        warning(
                            SYSTEM,
                            "EnergyConsumerSnapshot",
                            &format!(
                                "Ignoring consumer {} with out-of-range ordinal {ordinal}",
                                consumer.name
                            ),
                        );
                        continue;
                    }
                    output.other_total_charge_uc.as_mut().expect("created")[ordinal] = charge_uc;
                    output.other_uid_charges_uc.as_mut().expect("created")[ordinal] =
                        other_uid_charges;
                }
                unknown => {
                    warning(
                        SYSTEM,
                        "EnergyConsumerSnapshot",
                        &format!(
                            "Ignoring consumer {} of unknown type {unknown}",
                            consumer.name
                        ),
                    );
                }
            }
        }
        Some(output)
    }

    fn update_other_attribution(
        snapshots: &mut BTreeMap<i32, BTreeMap<i32, i64>>,
        consumer_id: i32,
        consumer_type: i32,
        attributions: &[EnergyConsumerAttribution],
        average_voltage_mv: i32,
        consumer_name: &str,
    ) -> Option<BTreeMap<i32, i64>> {
        if consumer_type != ENERGY_CONSUMER_OTHER {
            return None;
        }
        let Some(old) = snapshots.get_mut(&consumer_id) else {
            snapshots.insert(
                consumer_id,
                attributions
                    .iter()
                    .map(|attribution| (attribution.uid, attribution.energyUWs))
                    .collect(),
            );
            return None;
        };
        let mut deltas = BTreeMap::new();
        for attribution in attributions {
            let old_energy_uj = old
                .insert(attribution.uid, attribution.energyUWs)
                .unwrap_or(0);
            if old_energy_uj < 0 || attribution.energyUWs == old_energy_uj {
                continue;
            }
            let delta_uj = attribution.energyUWs.wrapping_sub(old_energy_uj);
            if delta_uj < 0 || average_voltage_mv <= 0 {
                error(
                    SYSTEM,
                    "EnergyConsumerSnapshot",
                    &format!(
                        "EnergyConsumer {consumer_name}: new energy ({}) but old energy ({old_energy_uj}). Average voltage ({average_voltage_mv}). Skipping.",
                        attribution.energyUWs
                    ),
                );
                continue;
            }
            deltas.insert(
                attribution.uid,
                calculate_charge_consumed_uc(delta_uj, average_voltage_mv),
            );
        }
        Some(deltas)
    }
}

fn set_ordinal(
    values: &mut Option<Vec<i64>>,
    count: usize,
    ordinal: usize,
    charge_uc: i64,
    consumer: &EnergyConsumer,
) {
    if ordinal >= count {
        warning(
            SYSTEM,
            "EnergyConsumerSnapshot",
            &format!(
                "Ignoring consumer {} with out-of-range ordinal {ordinal}",
                consumer.name
            ),
        );
        return;
    }
    values.get_or_insert_with(|| vec![0; count])[ordinal] = charge_uc;
}

fn calculate_charge_consumed_uc(delta_energy_uj: i64, average_voltage_mv: i32) -> i64 {
    delta_energy_uj
        .wrapping_mul(1_000)
        .wrapping_add(i64::from(average_voltage_mv / 2))
        / i64::from(average_voltage_mv)
}

fn sanitize_custom_bucket_name(name: &str) -> String {
    name.chars()
        .map(|character| {
            if java_character_is_whitespace(character) {
                ' '
            } else if matches!(character, '\u{0000}'..='\u{001f}' | '\u{007f}'..='\u{009f}') {
                '_'
            } else {
                character
            }
        })
        .collect()
}

fn java_character_is_whitespace(character: char) -> bool {
    matches!(
        character,
        '\u{0009}'..='\u{000d}'
            | '\u{001c}'..='\u{0020}'
            | '\u{1680}'
            | '\u{2000}'..='\u{2006}'
            | '\u{2008}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

struct ExternalStatsData {
    wifi: Option<NativeContextWifiManager>,
    telephony: Option<NativeContextTelephonyManager>,
    power_stats: Option<Arc<PowerStatsInternal>>,
    energy_snapshot: Option<EnergyConsumerSnapshot>,
    // BatteryExternalStatsWorker.mCurrentFuture/mUpdateFlags/mCurrentReason while the one
    // worker sync task is queued. The first reason wins and later requests merge flags.
    pending_sync: Option<PendingExternalSync>,
    // mOnBattery/mOnBatteryScreenOff are retained between mSyncTask snapshots, unlike its
    // mUseLatestStates flag (which resets true after each task begins).
    screen_battery: (bool, bool),
    screen_snapshot: Option<super::battery_state::ScreenSyncState>,
    use_latest_states: bool,
    current_future: Option<WorkerFuture>,
    wakelock_future: Option<WorkerFuture>,
    battery_level_future: Option<WorkerFuture>,
    process_state_future: Option<WorkerFuture>,
    uids_to_remove: Vec<i32>,
    #[allow(dead_code)] // Original lastCollectionTimeStamp stays live; query consumers are outside this worker submission window.
    last_collection_timestamp: i64,
}

pub(in crate::native_battery_stats_device_idle) struct PendingExternalSync {
    pub(in crate::native_battery_stats_device_idle) reason: String,
    pub(in crate::native_battery_stats_device_idle) flags: u32,
    pub(in crate::native_battery_stats_device_idle) screen_snapshot: Option<super::battery_state::ScreenSyncState>,
    pub(in crate::native_battery_stats_device_idle) uids_to_remove: Vec<i32>,
}

pub(in crate::native_battery_stats_device_idle) struct ExternalStatsWorker {
    monitor: Monitor,
    worker_lock: Monitor,
    executor: WorkerExecutor,
    data: Mutex<ExternalStatsData>,
}

pub(in crate::native_battery_stats_device_idle) struct ExternalSystemServices {
    wifi: Option<NativeContextWifiManager>,
    telephony: Option<NativeContextTelephonyManager>,
    power_stats: Option<Arc<PowerStatsInternal>>,
}

impl ExternalStatsWorker {
    pub(in crate::native_battery_stats_device_idle) fn new() -> Self {
        Self {
            monitor: Monitor::new(),
            worker_lock: Monitor::new(),
            executor: WorkerExecutor::new(),
            data: Mutex::new(ExternalStatsData {
                wifi: None,
                telephony: None,
                power_stats: None,
                energy_snapshot: None,
                pending_sync: None,
                screen_battery: (false, false),
                screen_snapshot: None,
                use_latest_states: true,
                current_future: None,
                wakelock_future: None,
                battery_level_future: None,
                process_state_future: None,
                uids_to_remove: Vec::new(),
                last_collection_timestamp: 0,
            }),
        }
    }

    /// Same original mWorkerLock, separate from synchronized scheduleSyncLocked. Callers keep
    /// it across controller requests/waits; the Rust storage mutex is never held across IPC.
    pub(in crate::native_battery_stats_device_idle) fn enter_worker_lock(&self) -> native_monitor_client::Guard<'_> {
        self.worker_lock.enter()
    }

    pub(in crate::native_battery_stats_device_idle) fn discover_system_services(&self, context: &NativeApplicationContext)
        -> Result<ExternalSystemServices, CallbackFailure> {
        let wifi = context.wifi_manager()?;
        let telephony = context.telephony_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let power_stats = PowerStatsInternal::local_service();
        Ok(ExternalSystemServices { wifi, telephony, power_stats })
    }

    pub(in crate::native_battery_stats_device_idle) fn wifi_manager(&self) -> Option<NativeContextWifiManager> {
        self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).wifi.clone()
    }

    pub(in crate::native_battery_stats_device_idle) fn telephony_manager(&self) -> Option<NativeContextTelephonyManager> {
        self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).telephony.clone()
    }

    /// The original synchronized scheduleSyncLocked: merge all already-queued callers into one
    /// Future, preserving the first reason. Submit under this monitor so another producer cannot
    /// merge into an unsubmitted task. Screen state always refreshes; its battery fields refresh
    /// only if no CPU update was already pending.
    pub(in crate::native_battery_stats_device_idle) fn schedule_sync(&self, owner: &Arc<super::Inner>, reason: &str, flags: u32,
        mut screen_snapshot: Option<super::battery_state::ScreenSyncState>,
        ) -> Result<WorkerFuture, CallbackFailure> {
        let _monitor = self.monitor.enter();
        if let Some(next) = screen_snapshot.as_mut() {
            let mut data = self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if data.current_future.is_some() && data.pending_sync.as_ref().map_or(false, |pending|
                pending.flags & UPDATE_CPU != 0) {
                next.on_battery = data.screen_battery.0;
                next.on_battery_screen_off = data.screen_battery.1;
            } else {
                data.screen_battery = (next.on_battery, next.on_battery_screen_off);
                data.use_latest_states = false;
            }
            data.screen_snapshot = screen_snapshot;
        }
        self.schedule_sync_locked(owner, reason, flags)
    }

    fn schedule_sync_locked(&self, owner: &Arc<super::Inner>, reason: &str, flags: u32)
        -> Result<WorkerFuture, CallbackFailure> {
        if self.executor.is_shutdown() { return Ok(WorkerFuture::shutdown_failure()); }
        {
            let mut data = self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(future) = data.current_future.clone() {
                data.pending_sync.as_mut().expect("same original pending fields").flags |= flags;
                return Ok(future);
            }
            // Original prefix remains committed if executor.submit throws. A later request
            // with mCurrentFuture still null overwrites these fields, not a rollback here.
            data.pending_sync = Some(PendingExternalSync {
                reason: reason.to_owned(), flags, screen_snapshot: None,
                uids_to_remove: Vec::new(),
            });
        }
        let future = self.executor.submit(owner, WorkerEvent::SyncPending, 0)?;
        self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).current_future = Some(future.clone());
        Ok(future)
    }

    /// mSyncTask takes and clears its pending snapshot before collection, allowing a later
    /// request to enqueue another task while this one performs potentially blocking I/O.
    pub(in crate::native_battery_stats_device_idle) fn take_sync(&self) -> Result<PendingExternalSync, CallbackFailure> {
        let _monitor = self.monitor.enter();
        let pending = {
            let mut data = self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut pending = data.pending_sync.take().expect("submitted original mSyncTask");
            pending.uids_to_remove = std::mem::take(&mut data.uids_to_remove);
            if !data.use_latest_states { pending.screen_snapshot = data.screen_snapshot.clone(); }
            data.current_future = None;
            data.use_latest_states = true;
            pending
        };
        if pending.flags & UPDATE_ALL == UPDATE_ALL { self.cancel_locked(CpuSyncKind::BatteryLevel)?; }
        if pending.flags & UPDATE_CPU != 0 { self.cancel_locked(CpuSyncKind::Wakelock)?; }
        if pending.flags & (UPDATE_WIFI | UPDATE_RADIO | UPDATE_BT) == UPDATE_WIFI | UPDATE_RADIO | UPDATE_BT {
            self.cancel_locked(CpuSyncKind::ProcessState(0))?;
        }
        // Keep this immutable snapshot outside the object monitor during controller IPC.
        Ok(pending)
    }

    pub(in crate::native_battery_stats_device_idle) fn schedule_delayed(&self, owner: &Arc<super::Inner>, kind: CpuSyncKind,
        delay_millis: i64) -> Result<WorkerFuture, CallbackFailure> {
        let _monitor = self.monitor.enter();
        let old = {
            let data = self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            Self::delayed_slot(&data, kind).clone()
        };
        let future = if self.executor.is_shutdown() {
            WorkerFuture::shutdown_failure()
        } else if let Some(old) = old {
            if delay_millis != 0 { return Ok(old); }
            old.cancel()?;
            self.executor.submit(owner, WorkerEvent::SyncExternal(kind), delay_millis)?
        } else {
            self.executor.submit(owner, WorkerEvent::SyncExternal(kind), delay_millis)?
        };
        let mut data = self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *Self::delayed_slot_mut(&mut data, kind) = Some(future.clone());
        Ok(future)
    }

    fn delayed_slot(data: &ExternalStatsData, kind: CpuSyncKind) -> &Option<WorkerFuture> {
        match kind { CpuSyncKind::Wakelock => &data.wakelock_future,
            CpuSyncKind::BatteryLevel => &data.battery_level_future,
            CpuSyncKind::ProcessState(_) => &data.process_state_future }
    }
    fn delayed_slot_mut(data: &mut ExternalStatsData, kind: CpuSyncKind) -> &mut Option<WorkerFuture> {
        match kind { CpuSyncKind::Wakelock => &mut data.wakelock_future,
            CpuSyncKind::BatteryLevel => &mut data.battery_level_future,
            CpuSyncKind::ProcessState(_) => &mut data.process_state_future }
    }
    fn cancel_locked(&self, kind: CpuSyncKind) -> Result<(), CallbackFailure> {
        let old = Self::delayed_slot(&self.data.lock().unwrap_or_else(|p| p.into_inner()), kind).clone();
        if let Some(old) = old {
            old.cancel()?;
            *Self::delayed_slot_mut(&mut self.data.lock().unwrap_or_else(|p| p.into_inner()), kind) = None;
        }
        Ok(())
    }
    pub(in crate::native_battery_stats_device_idle) fn cancel_wakelock(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        self.cancel_locked(CpuSyncKind::Wakelock)
    }
    pub(in crate::native_battery_stats_device_idle) fn schedule_write(&self, owner: &Arc<super::Inner>) -> Result<WorkerFuture, CallbackFailure> {
        let _monitor = self.monitor.enter();
        if self.executor.is_shutdown() { return Ok(WorkerFuture::shutdown_failure()); }
        self.schedule_sync_locked(owner, "write", UPDATE_ALL)?;
        self.executor.submit(owner, WorkerEvent::Write, 0)
    }
    pub(in crate::native_battery_stats_device_idle) fn schedule_remove_uid(&self, owner: &Arc<super::Inner>, uid: i32)
        -> Result<WorkerFuture, CallbackFailure> {
        let _monitor = self.monitor.enter();
        self.data.lock().unwrap_or_else(|p| p.into_inner()).uids_to_remove.push(uid);
        self.schedule_sync_locked(owner, "remove-uid", UPDATE_CPU)
    }
    pub(in crate::native_battery_stats_device_idle) fn schedule_runnable(&self, owner: &Arc<super::Inner>, event: WorkerEvent)
        -> Result<(), CallbackFailure> {
        if !self.executor.is_shutdown() { self.executor.submit(owner, event, 0)?; }
        Ok(())
    }
    pub(in crate::native_battery_stats_device_idle) fn finish_collection(&self, flags: u32) {
        let _monitor = self.monitor.enter();
        let mut data = self.data.lock().unwrap_or_else(|p| p.into_inner());
        if flags & 0x80 != 0 { data.last_collection_timestamp = 0; }
        else if flags & UPDATE_ALL == UPDATE_ALL {
            data.last_collection_timestamp = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
        }
    }
    pub(in crate::native_battery_stats_device_idle) fn shutdown(&self) -> Result<(), CallbackFailure> {
        self.executor.shutdown_now()
    }


    pub(in crate::native_battery_stats_device_idle) fn system_services_ready(
        &self,
        voltage_mv: i32,
        services: ExternalSystemServices,
    ) -> Result<Option<EnergyConsumerConfig>, Box<dyn std::error::Error + Send + Sync>> {
        let _worker_lock = self.worker_lock.enter();
        let power_stats = services.power_stats;
        {
            let mut data = self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            data.wifi = services.wifi;
            data.telephony = services.telephony;
            data.power_stats = power_stats.clone();
            data.energy_snapshot = None;
        }
        let Some(power_stats) = power_stats.as_ref() else {
            return Ok(None);
        };
        let Some(consumers) = power_stats.get_energy_consumer_info()? else {
            return Ok(None);
        };
        let consumers: BTreeMap<_, _> = consumers
            .into_iter()
            .filter(|consumer| {
                if consumer.ordinal == 0
                    || matches!(
                        i32::from(consumer.r#type.0),
                        ENERGY_CONSUMER_OTHER
                            | ENERGY_CONSUMER_CPU_CLUSTER
                            | ENERGY_CONSUMER_DISPLAY
                    )
                {
                    true
                } else {
                    warning(
                        SYSTEM,
                        "BatteryExternalStatsWorker",
                        &format!(
                            "EnergyConsumer '{}' has unexpected ordinal {} for type {}",
                            consumer.name, consumer.ordinal, i32::from(consumer.r#type.0)
                        ),
                    );
                    false
                }
            })
            .map(|consumer| (consumer.id, consumer))
            .collect();
        if consumers.is_empty() {
            return Ok(None);
        }
        let mut snapshot = EnergyConsumerSnapshot::new(consumers);
        let config = snapshot.config();
        let query = power_stats.get_energy_consumed_async(Arc::from([]));
        match query.get_timeout_millis(POWER_STATS_QUERY_TIMEOUT_MILLIS) {
            Ok(initial) => {
                if let Some(initial) = initial.as_deref() {
                    snapshot.update_and_get_delta(initial, voltage_mv);
                }
            }
            Err(query_error) => {
                warning(
                    SYSTEM,
                    "BatteryExternalStatsWorker",
                    &format!(
                        "timeout, interrupt, or exception reading initial getEnergyConsumedAsync: {}",
                        power_stats_wait_failure(query_error),
                    ),
                );
            }
        }
        self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).energy_snapshot = Some(snapshot);
        Ok(Some(config))
    }

    /// Start the original energy Future before requesting Wi-Fi/Telephony controller info.
    /// The original mWorkerLock guards this sequence; the Rust data borrow ends before IPC.
    pub(in crate::native_battery_stats_device_idle) fn begin_energy_query(&self, update_flags: u32) -> Option<Query<EnergyConsumerResult>> {
        let (power_stats, ids) = {
            let data = self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let (Some(power_stats), Some(snapshot)) =
                (data.power_stats.clone(), data.energy_snapshot.as_ref()) else { return None; };
            let ids = if update_flags == UPDATE_ALL { Vec::new() } else {
                snapshot.consumers.values()
                    .filter(|consumer| consumer_requested(i32::from(consumer.r#type.0), update_flags))
                    .map(|consumer| consumer.id).collect()
            };
            (power_stats, ids)
        };
        if update_flags != UPDATE_ALL && ids.is_empty() {
            return None;
        }
        Some(power_stats.get_energy_consumed_async(ids.into()))
    }

    /// Original Future.get after controller receivers; each delta advances the one snapshot.
    pub(in crate::native_battery_stats_device_idle) fn finish_energy_query(&self, query: Option<Query<EnergyConsumerResult>>,
        voltage_mv: i32) -> Option<EnergyConsumerDelta> {
        let query = query?;
        let results = match query.get_timeout_millis(POWER_STATS_QUERY_TIMEOUT_MILLIS) {
            Ok(results) => results,
            Err(query_error) => {
                warning(
                    SYSTEM,
                    "BatteryExternalStatsWorker",
                    &format!(
                        "timeout, interrupt, or exception reading getEnergyConsumedAsync: {}",
                        power_stats_wait_failure(query_error),
                    ),
                );
                return None;
            }
        };
        self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
            .energy_snapshot.as_mut()?.update_and_get_delta(results.as_deref()?, voltage_mv)
    }

}

fn consumer_requested(consumer_type: i32, flags: u32) -> bool {
    match consumer_type {
        ENERGY_CONSUMER_BLUETOOTH => flags & UPDATE_BT != 0,
        ENERGY_CONSUMER_CPU_CLUSTER => flags & UPDATE_CPU != 0,
        ENERGY_CONSUMER_DISPLAY => flags & UPDATE_DISPLAY != 0,
        ENERGY_CONSUMER_MOBILE_RADIO => flags & UPDATE_RADIO != 0,
        ENERGY_CONSUMER_WIFI => flags & UPDATE_WIFI != 0,
        ENERGY_CONSUMER_CAMERA => flags & UPDATE_CAMERA != 0,
        // GNSS and custom consumers are only queried by UPDATE_ALL in the original worker.
        _ => false,
    }
}

struct PlatformIdleStateData {
    internal: Option<Arc<PowerStatsInternal>>,
    entity_names: BTreeMap<i32, String>,
    state_names: BTreeMap<i32, BTreeMap<i32, String>>,
}

pub(in crate::native_battery_stats_device_idle) struct PlatformIdleState {
    data: Mutex<PlatformIdleStateData>,
}

impl PlatformIdleState {
    pub(in crate::native_battery_stats_device_idle) fn new() -> Self {
        Self {
            data: Mutex::new(PlatformIdleStateData {
                internal: None,
                entity_names: BTreeMap::new(),
                state_names: BTreeMap::new(),
            }),
        }
    }

    /// BatteryStatsService.systemServicesReady's original PowerStatsInternal lookup and metadata
    /// population. The HAL query remains under the service's power-stats lock.
    pub(in crate::native_battery_stats_device_idle) fn system_services_ready(
        &self,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let mut data = self
            .data
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        data.internal = PowerStatsInternal::local_service();
        data.entity_names.clear();
        data.state_names.clear();
        let Some(internal) = data.internal.as_ref() else {
            error(SYSTEM, "BatteryStatsService", "Could not register PowerStatsInternal");
            return Ok(());
        };
        let Some(entities) = internal.get_power_entity_info()? else {
            return Ok(());
        };
        populate_power_entity_maps(&mut data, entities)?;
        Ok(())
    }

    fn state_residency(internal: &PowerStatsInternal)
        -> Result<Arc<Option<Vec<StateResidencyResult>>>, GetError> {
        internal.get_state_residency_async(Arc::from([]))
            .get_timeout_millis(POWER_STATS_QUERY_TIMEOUT_MILLIS)
    }

    fn empty() -> Option<Vec<u16>> {
        Some(EMPTY_LOW_POWER_STATS.to_utf16_vec())
    }

    /// BatteryStatsImpl.fillLowPowerStats' BatteryStatsService callback. Query failures and null
    /// results leave the temporary RPM snapshot empty, as in the original callback.
    pub(in crate::native_battery_stats_device_idle) fn fill_low_power_stats(&self) -> RpmStats {
        let data = self
            .data
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(internal) = data.internal.as_deref() else { return RpmStats::default(); };
        if data.entity_names.is_empty() || data.state_names.is_empty() {
            return RpmStats::default();
        }
        let results = match Self::state_residency(internal) {
            Ok(results) => results,
            Err(query_error) => {
                error(
                    SYSTEM,
                    "BatteryStatsService",
                    &format!("Failed to getStateResidencyAsync: {}", power_stats_wait_failure(query_error)),
                );
                return RpmStats::default();
            }
        };
        let mut stats = RpmStats::default();
        let Some(results) = results.as_deref() else { return stats; };
        for result in results {
            let subsystem_name = data
                .entity_names
                .get(&result.id)
                .cloned()
                .unwrap_or_else(|| "null".to_owned());
            let states = stats.subsystems.entry(subsystem_name).or_default();
            for residency in &result.stateResidencyData {
                let state_name = data
                    .state_names
                    .get(&result.id)
                    .and_then(|names| names.get(&residency.id))
                    .cloned()
                    .unwrap_or_else(|| "null".to_owned());
                states.insert(
                    state_name,
                    RpmStateElement {
                        time_ms: residency.totalTimeInStateMs,
                        count: residency.totalStateEntryCount as i32,
                    },
                );
            }
        }
        stats
    }
}

#[derive(Default)]
pub(in crate::native_battery_stats_device_idle) struct RpmStats {
    pub(in crate::native_battery_stats_device_idle) subsystems: BTreeMap<String, BTreeMap<String, RpmStateElement>>,
}

pub(in crate::native_battery_stats_device_idle) struct RpmStateElement {
    pub(in crate::native_battery_stats_device_idle) time_ms: i64,
    pub(in crate::native_battery_stats_device_idle) count: i32,
}

fn populate_power_entity_maps(
    data: &mut PlatformIdleStateData,
    entities: Vec<PowerEntity>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    for entity in entities {
        let states = entity.states.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Power entity {} has a null state array", entity.id),
            )
        })?;
        data.entity_names.insert(entity.id, entity.name);
        data.state_names.insert(
            entity.id,
            states
                .into_iter()
                .map(|state| (state.id, state.name))
                .collect(),
        );
    }
    Ok(())
}

impl crate::native_battery_stats_device_idle::HistoryStepPlatformIdleState for PlatformIdleState {
    fn get_subsystem_low_power_stats(
        &self,
    ) -> native_framework::native_battery_stats_history::Result<Option<Vec<u16>>> {
        let data = self
            .data
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(internal) = data.internal.as_deref() else { return Ok(Self::empty()); };
        if data.entity_names.is_empty() || data.state_names.is_empty() {
            return Ok(Self::empty());
        }
        let results = match Self::state_residency(internal) {
            Ok(results) => results,
            Err(query_error) => {
                error(
                    SYSTEM,
                    "BatteryStatsService",
                    &format!("Failed to getStateResidencyAsync: {}", power_stats_wait_failure(query_error)),
                );
                return Ok(Self::empty());
            }
        };

        let Some(results) = results.as_deref().filter(|values| !values.is_empty()) else {
            return Ok(Self::empty());
        };
        let mut output: Vec<u16> = "SubsystemPowerState".to_utf16_vec();
        let mut chars_left = MAX_LOW_POWER_STATS_SIZE;
        for (index, result) in results.iter().enumerate() {
            let entity_name = data
                .entity_names
                .get(&result.id)
                .map_or("null", String::as_str);
            let mut subsystem = format!(" subsystem_{index} name={entity_name}");
            for (state_index, residency) in result.stateResidencyData.iter().enumerate() {
                let state_name = data
                    .state_names
                    .get(&result.id)
                    .and_then(|states| states.get(&residency.id))
                    .map_or("null", String::as_str);
                subsystem.push_str(&format!(
                    " state_{state_index} name={state_name} time={} count={} last entry={}",
                    residency.totalTimeInStateMs,
                    residency.totalStateEntryCount,
                    residency.lastEntryTimestampMs
                ));
            }
            let encoded: Vec<u16> = subsystem.to_utf16_vec();
            if encoded.len() <= chars_left {
                chars_left -= encoded.len();
                output.extend(encoded);
            } else {
                error(
                    SYSTEM,
                    "BatteryStatsService",
                    "getSubsystemLowPowerStats: buffer not enough",
                );
                break;
            }
        }
        Ok(Some(output))
    }
}

use native_framework::native_kernel_cpu_readers::uid_time::{
    KernelCpuUidUserSysTimeReader, KernelCpuUidFreqTimeReader,
    KernelCpuUidActiveTimeReader, KernelCpuUidClusterTimeReader, CpuClusterProfile,
};

/// Each reader / member / original BatteryStatsImpl CPU accounting reader / Impl end.
/// Source singletons and BPF caches stay in the shared Framework artifact. The Impl's
/// frequency field in uid_process_state is a separate original consumer cache.
pub(in crate::native_battery_stats_device_idle) struct CpuStatsCollector {
    pub(in crate::native_battery_stats_device_idle) user_sys: KernelCpuUidUserSysTimeReader,
    pub(in crate::native_battery_stats_device_idle) frequency: KernelCpuUidFreqTimeReader,
    pub(in crate::native_battery_stats_device_idle) active: KernelCpuUidActiveTimeReader,
    pub(in crate::native_battery_stats_device_idle) cluster: KernelCpuUidClusterTimeReader,
    pub(in crate::native_battery_stats_device_idle) track_active_cluster_time: bool,
    // system_server_reader / member / original SystemServerCpuThreadReader's kernel source /
    // BatteryStatsImpl end; the existing outer cpu_stats mutex serializes its callers.
    system_server_reader: native_framework::native_kernel_cpu_readers::single_process::KernelSingleProcessCpuThreadReader,
}
impl CpuStatsCollector {
    pub(in crate::native_battery_stats_device_idle) fn new(clock: Arc<dyn native_framework::native_battery_stats_history::Clock>) -> Result<Self, CallbackFailure> {
        let clock: native_framework::native_kernel_cpu_readers::uid_time::Clock =
            Arc::new(move || Ok(clock.elapsed_realtime_millis()));
        Ok(Self {
            user_sys: KernelCpuUidUserSysTimeReader::with_clock(true, clock.clone())?,
            frequency: KernelCpuUidFreqTimeReader::with_clock(true, clock.clone())?,
            active: KernelCpuUidActiveTimeReader::with_clock(true, clock.clone())?,
            cluster: KernelCpuUidClusterTimeReader::with_clock(true, clock)?,
            track_active_cluster_time: true,
            system_server_reader: native_framework::native_kernel_cpu_readers::single_process::KernelSingleProcessCpuThreadReader::create(
                std::process::id() as i32),
        })
    }

    pub(in crate::native_battery_stats_device_idle) fn start_system_server_tracking(&self) -> Result<(), CallbackFailure> {
        self.system_server_reader.start_tracking_thread_cpu_times()
    }

    pub(in crate::native_battery_stats_device_idle) fn read_frequency_dimensions(
        &mut self,
        profile: &native_framework::native_power_profile::PowerProfileCpuProjection,
    ) -> Result<Option<native_framework::native_kernel_cpu_readers::uid_bpf::Times>, CallbackFailure> {
        // This adapter borrows only PowerProfile's original CPU query facet. Resource and
        // process-shared profile state remain in their existing owner.
        struct Profile<'a>(&'a native_framework::native_power_profile::PowerProfileCpuProjection);
        impl CpuClusterProfile for Profile<'_> {
            fn cpu_cluster_count(&self) -> usize { self.0.cpu_cluster_count() }
            fn speed_steps_in_cluster(&self, index: usize) -> usize { self.0.speed_steps_in_cluster(index) }
        }
        self.frequency.read_freqs(&Profile(profile))
    }

    pub(in crate::native_battery_stats_device_idle) fn is_fast_cpu_times_reader(&self) -> bool { self.frequency.is_fast_cpu_times_reader() }
    pub(in crate::native_battery_stats_device_idle) fn frequency_uid_count(&self) -> usize {
        self.frequency.get_all_uid_cpu_freq_time_ms().lock().unwrap_or_else(|e| e.into_inner()).len()
    }
    pub(in crate::native_battery_stats_device_idle) fn frequency_uid_at(&self, index: usize) -> i32 {
        self.frequency.get_all_uid_cpu_freq_time_ms().lock().unwrap_or_else(|e| e.into_inner())[index].0
    }

    pub(in crate::native_battery_stats_device_idle) fn set_binder_thread_native_ids(&mut self, native_tids: &[i32]) -> Result<(), CallbackFailure> {
        self.system_server_reader.set_selected_thread_ids(native_tids)
    }

    pub(in crate::native_battery_stats_device_idle) fn set_constants(&mut self, track_active_cluster_time: bool, throttle_millis: i64) {
        self.track_active_cluster_time = track_active_cluster_time;
        self.user_sys.set_throttle(throttle_millis);
        self.frequency.set_throttle(throttle_millis);
        self.active.set_throttle(throttle_millis);
        self.cluster.set_throttle(throttle_millis);
    }

    pub(in crate::native_battery_stats_device_idle) fn remove_uid(&mut self, uid: i32) -> Result<(), CallbackFailure> {
        self.user_sys.remove_uid(uid)?;
        self.frequency.remove_uid(uid)?;
        if self.track_active_cluster_time {
            self.active.remove_uid(uid)?;
            self.cluster.remove_uid(uid)?;
        }
        Ok(())
    }

}
