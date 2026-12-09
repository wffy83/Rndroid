// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl.HistoryStepDetailsCalculatorImpl, not a History-owned CPU collector.
//!
//! The future Service/Impl composition must borrow its one mUidStats and install its actual
//! BatteryExternalStatsWorker and PlatformIdleStateCallback. This module creates no thread,
//! kernel reader, UID cache or no-op production callback. It does not complete that composition.

use native_framework::native_battery_stats_history::{HistoryStepDetails, Result, StepDetailsCalculator};
use native_framework::native_battery_stats_history::BatteryStatsParcel;
use std::collections::BTreeMap;

/// The single reached BatteryStatsImpl.Uid row in Impl.mUidStats. History borrows only its
/// step fields; CPU accounting, Binder calls, timers, and process state retain this same Uid.
#[derive(Default)]
pub struct UidHistoryStepTimes {
    pub last_user_ms: i64,
    pub last_system_ms: i64,
    pub current_user_ms: i64,
    pub current_system_ms: i64,
    pub(in crate::native_battery_stats_device_idle) vibrator_on_timer: Option<crate::native_battery_stats_device_idle::batch_timer::BatchTimer>,
    pub(in crate::native_battery_stats_device_idle) process_state: Option<crate::native_battery_stats_device_idle::uid_process_state::UidProcessState>,
    pub(in crate::native_battery_stats_device_idle) summary: crate::native_battery_stats_device_idle::uid_summary::UidSummary,
    pub(in crate::native_battery_stats_device_idle) collections: crate::native_battery_stats_device_idle::uid_collections::UidCollections,
    pub(in crate::native_battery_stats_device_idle) energy_consumer_stats: Option<native_framework::native_energy_consumer_stats::EnergyConsumerStats>,
    // Original Uid controller members start null and are not persisted by v212 summary.
    // Controller attribution creates these same members, never a separate UID table.
    pub(in crate::native_battery_stats_device_idle) wifi_controller_activity:
        Option<crate::native_battery_stats_device_idle::controller_activity_summary::ControllerActivityCounterSummary>,
    pub(in crate::native_battery_stats_device_idle) bluetooth_controller_activity:
        Option<crate::native_battery_stats_device_idle::controller_activity_summary::ControllerActivityCounterSummary>,
    pub(in crate::native_battery_stats_device_idle) cpu: UidBatteryCpuTimes,
    pub(in crate::native_battery_stats_device_idle) binder: crate::native_battery_stats_device_idle::battery_state::UidBinderCallAccounting,
    // Original transient Uid.mChildUids, in this same canonical row (not persisted).
    pub(in crate::native_battery_stats_device_idle) child_uids: BTreeMap<i32, crate::native_battery_stats_device_idle::uid_process_state::ChildUid>,
}

impl UidHistoryStepTimes {
    /// getUidStatsLocked creates the single original Uid with both caller-sampled clocks.
    /// The optional field remains for legacy/default test construction, not production lookup.
    pub(in crate::native_battery_stats_device_idle) fn new(elapsed_ms: i64, uptime_ms: i64) -> Self {
        Self {
            process_state: Some(crate::native_battery_stats_device_idle::uid_process_state::UidProcessState::new(
                elapsed_ms, uptime_ms,
            )),
            summary: crate::native_battery_stats_device_idle::uid_summary::UidSummary::new(),
            ..Self::default()
        }
    }

    #[allow(dead_code)] // Complete v212 Uid reader owns the surrounding stream and errors.
    pub(in crate::native_battery_stats_device_idle) fn read_time_base_summaries(&mut self, input: &mut BatteryStatsParcel)
        -> Result<()> {
        let process = self.process_state.as_mut().ok_or_else(||
            native_framework::native_battery_stats_history::Error::Format(
                "BatteryStats Uid lacks its constructor state".to_owned()))?;
        process.background_time_base.read_summary(input);
        process.screen_off_background_time_base.read_summary(input);
        Ok(())
    }

    #[allow(dead_code)] // Complete v212 Uid writer owns the surrounding stream and errors.
    pub(in crate::native_battery_stats_device_idle) fn write_time_base_summaries(&self, output: &mut BatteryStatsParcel,
        now_uptime_us: i64, now_realtime_us: i64) -> Result<()> {
        let process = self.process_state.as_ref().ok_or_else(||
            native_framework::native_battery_stats_history::Error::Format(
                "BatteryStats Uid lacks its constructor state".to_owned()))?;
        process.background_time_base.write_summary(output, now_uptime_us, now_realtime_us)?;
        process.screen_off_background_time_base.write_summary(output, now_uptime_us, now_realtime_us)
    }
}

/// CPU accounting fields of the same original BatteryStatsImpl.Uid authority. This is a
/// projection of the row above, not a separately keyed owner or lifetime.
#[derive(Default)]
pub struct UidBatteryCpuTimes {
    pub user_time_us: u64,
    pub system_time_us: u64,
    pub(in crate::native_battery_stats_device_idle) cluster_speed_times_us:
        Option<Vec<Option<Vec<Option<crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounter>>>>>,
    pub(in crate::native_battery_stats_device_idle) frequency_times_ms: Option<crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounterArray>,
    pub(in crate::native_battery_stats_device_idle) screen_off_frequency_times_ms:
        Option<crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounterArray>,
    pub(in crate::native_battery_stats_device_idle) cluster_times_ms: crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounterArray,
    pub(in crate::native_battery_stats_device_idle) mobile_radio_ap_wakeup_count:
        Option<crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounter>,
    pub(in crate::native_battery_stats_device_idle) wifi_radio_ap_wakeup_count:
        Option<crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounter>,
    /// BatteryStatsImpl.Uid.mProcessStats, keyed by the original process name.
    pub processes: BTreeMap<Option<Vec<u16>>, ProcessBatteryCpuTimes>,
}

#[derive(Default)]
pub struct ProcessBatteryCpuTimes {
    pub user_time_ms: i64,
    pub system_time_ms: i64,
    pub foreground_time_ms: i64,
    pub starts: i32,
    pub crashes: i32,
    pub anrs: i32,
    pub(in crate::native_battery_stats_device_idle) excessive_power: Option<Vec<ExcessivePower>>,
}

/// BatteryStatsImpl.Uid.Proc.ExcessivePower in the same process row.
pub(in crate::native_battery_stats_device_idle) struct ExcessivePower {
    pub(in crate::native_battery_stats_device_idle) kind: i32,
    pub(in crate::native_battery_stats_device_idle) over_time_ms: i64,
    pub(in crate::native_battery_stats_device_idle) used_time_ms: i64,
}

impl ProcessBatteryCpuTimes {
    #[allow(dead_code)] // Full v212 Uid reader calls this after each process name.
    pub(in crate::native_battery_stats_device_idle) fn read_summary(&mut self, input: &mut BatteryStatsParcel) -> Result<()> {
        self.user_time_ms = input.read_i64();
        self.system_time_ms = input.read_i64();
        self.foreground_time_ms = input.read_i64();
        self.starts = input.read_i32();
        self.crashes = input.read_i32();
        self.anrs = input.read_i32();
        let count = input.read_i32();
        if count == 0 {
            self.excessive_power = None;
            return Ok(());
        }
        if count > 10_000 {
            return Err(native_framework::native_battery_stats_history::Error::Format(format!(
                "File corrupt: too many excessive power entries {count}"
            )));
        }
        let mut entries = Vec::new();
        if count > 0 {
            entries.try_reserve_exact(count as usize).map_err(|error|
                native_framework::native_battery_stats_history::Error::Dependency(Box::new(error)))?;
        }
        for _ in 0..count {
            entries.push(ExcessivePower {
                kind: input.read_i32(),
                over_time_ms: input.read_i64(),
                used_time_ms: input.read_i64(),
            });
        }
        self.excessive_power = Some(entries);
        Ok(())
    }

    #[allow(dead_code)] // Full v212 writer keeps the process row's original Parcel slot.
    pub(in crate::native_battery_stats_device_idle) fn write_summary(&self, output: &mut BatteryStatsParcel) -> Result<()> {
        output.i64(self.user_time_ms)?;
        output.i64(self.system_time_ms)?;
        output.i64(self.foreground_time_ms)?;
        output.i32(self.starts)?;
        output.i32(self.crashes)?;
        output.i32(self.anrs)?;
        let count = self.excessive_power.as_ref().map_or(0, Vec::len);
        let count = i32::try_from(count).map_err(|_| {
            native_framework::native_battery_stats_history::Error::Format(
                "BatteryStats excessive power entries exceed Parcel count".to_owned())
        })?;
        output.i32(count)?;
        if let Some(entries) = &self.excessive_power {
            for entry in entries {
                output.i32(entry.kind)?;
                output.i64(entry.over_time_ms)?;
                output.i64(entry.used_time_ms)?;
            }
        }
        Ok(())
    }
}

/// The reached original ExternalStatsSync method. The caller ignores the returned Java Future:
/// a failed Future (including worker shutdown) is not a synchronous failure of this method.
/// An adapter must report only failures thrown while scheduling, and must not wait for CPU work.
pub trait HistoryStepExternalStatsSync: Send + Sync {
    fn schedule_cpu_sync_due_to_wakelock_change(&self, delay_millis: i64) -> Result<()>;
}

/// Original BatteryStatsImpl.PlatformIdleStateCallback.getSubsystemLowPowerStats, including
/// its nullable UTF-16 result. The actual service callback must not be replaced with null data.
pub trait HistoryStepPlatformIdleState: Send + Sync {
    fn get_subsystem_low_power_stats(&self) -> Result<Option<Vec<u16>>>;
}

#[derive(Default)]
pub struct HistoryStepDetailsCalculatorImpl {
    details: HistoryStepDetails,
    has_details: bool,
    update_requested: bool,
    // CPU user/system followed by /proc/stat user/system/iowait/irq/softirq/idle, all in ms.
    last: [i64; 8],
    current: [i64; 8],
}

impl HistoryStepDetailsCalculatorImpl {
    /// Original addCpuStats called by addCpuStatsLocked; Java int inputs widen before adding
    /// to the long accumulators. Overflow wraps, rather than saturating or rejecting a sample.
    pub fn add_cpu_stats(&mut self, samples_ms: [i32; 8]) {
        for (current, sample) in self.current.iter_mut().zip(samples_ms) {
            *current = current.wrapping_add(i64::from(sample));
        }
    }

    pub fn finish_adding_cpu_locked(&mut self) {
        self.has_details = true;
        self.update_requested = false;
    }

    pub fn clear(&mut self) {
        self.has_details = false;
        self.last = [0; 8];
        self.current = [0; 8];
        // Original clear does not clear mUpdateRequested, mDetails or the UID fields.
    }

    /// Borrows the original Impl state under the caller's mStats lock for a History operation.
    /// The UID map is not cloned or retained by History; BTreeMap preserves SparseArray's
    /// ascending UID iteration (including equal CPU totals' original tie ordering).
    pub fn for_history<'a>(
        &'a mut self,
        uid_stats: &'a mut BTreeMap<i32, Box<UidHistoryStepTimes>>,
        external_sync: &'a dyn HistoryStepExternalStatsSync,
        platform_idle_state: Option<&'a dyn HistoryStepPlatformIdleState>,
    ) -> HistoryStepDetailsAccess<'a> {
        HistoryStepDetailsAccess {
            calculator: self,
            uid_stats,
            external_sync,
            platform_idle_state,
        }
    }
}

/// Borrowed call-side adapter only; all mutable state remains in the original Impl/Uid fields.
pub struct HistoryStepDetailsAccess<'a> {
    calculator: &'a mut HistoryStepDetailsCalculatorImpl,
    uid_stats: &'a mut BTreeMap<i32, Box<UidHistoryStepTimes>>,
    external_sync: &'a dyn HistoryStepExternalStatsSync,
    platform_idle_state: Option<&'a dyn HistoryStepPlatformIdleState>,
}

impl StepDetailsCalculator for HistoryStepDetailsAccess<'_> {
    fn get_history_step_details(&mut self) -> Result<Option<HistoryStepDetails>> {
        let calculator = &mut self.calculator;
        if !calculator.update_requested {
            // Preserve this mutation even if scheduling or the platform callback throws.
            calculator.update_requested = true;
            self.external_sync
                .schedule_cpu_sync_due_to_wakelock_change(0)?;
            if let Some(platform) = self.platform_idle_state {
                calculator.details.subsystem_power_state =
                    platform.get_subsystem_low_power_stats()?;
            }
        }

        if !calculator.has_details {
            for uid in self.uid_stats.values_mut() {
                uid.last_user_ms = uid.current_user_ms;
                uid.last_system_ms = uid.current_system_ms;
            }
            calculator.last = calculator.current;
            return Ok(None);
        }

        let deltas: [i32; 8] = std::array::from_fn(|index| {
            calculator.current[index].wrapping_sub(calculator.last[index]) as i32
        });
        calculator.details.user_time = deltas[0];
        calculator.details.system_time = deltas[1];
        calculator.details.stat_times.copy_from_slice(&deltas[2..]);
        calculator.details.app_cpu = [[-1, 0, 0]; 3];
        for (&uid, times) in self.uid_stats.iter_mut() {
            let user = times.current_user_ms.wrapping_sub(times.last_user_ms) as i32;
            let system = times.current_system_ms.wrapping_sub(times.last_system_ms) as i32;
            let total = user.wrapping_add(system);
            times.last_user_ms = times.current_user_ms;
            times.last_system_ms = times.current_system_ms;
            let top = &mut calculator.details.app_cpu;
            if total <= top[2][1].wrapping_add(top[2][2]) {
                continue;
            }
            let entry = [uid, user, system];
            if total <= top[1][1].wrapping_add(top[1][2]) {
                top[2] = entry;
            } else {
                top[2] = top[1];
                if total <= top[0][1].wrapping_add(top[0][2]) {
                    top[1] = entry;
                } else {
                    top[1] = top[0];
                    top[0] = entry;
                }
            }
        }
        calculator.last = calculator.current;
        Ok(Some(calculator.details.clone()))
    }

    fn clear(&mut self) {
        self.calculator.clear();
    }
}
